/// <reference lib="webworker" />
// WorkerHost: the engine and its frame loop live here, away from the page's main thread.
import { ControlBlockReader, type InputSnapshot } from "./control-block";
import { applyIndicator, catalogOf, runLoop, toolCatalogOf, type InputSource, type LoopHandle } from "./loop";
import type {
  ChartLook,
  DataCommand,
  DrawingCommand,
  FeedSpec,
  FromWorker,
  IndicatorSpec,
  RendererInfo,
  ToWorker,
} from "./protocol";
import init, { createEngineOffscreen, type ChartEngine } from "./wasm/speedycharts_wasm.js";

const scope = self as unknown as DedicatedWorkerGlobalScope;
const post = (m: FromWorker) => scope.postMessage(m);

let loop: LoopHandle | null = null;
let latest: InputSnapshot | null = null; // used only without SharedArrayBuffer
// Settings and data can arrive before the engine is ready.
let continuous = false;
let pendingData: DataCommand | null = null;
let pendingFeed: FeedSpec | null = null;
let look: ChartLook = {};
let engineRef: ChartEngine | null = null;
const indicators = new Map<number, IndicatorSpec>();
// Drawing commands sent before the engine was ready, in order.
const pendingDrawing: DrawingCommand[] = [];
let pendingLink: number | null = null;
let pendingView: [number, number] | null = null;

function drawing(command: DrawingCommand) {
  const err = loop?.drawing(command);
  if (err) post({ type: "drawingError", message: err });
}

function indicator(id: number, spec: IndicatorSpec | null) {
  if (!engineRef) return;
  const err = applyIndicator(engineRef, id, spec);
  if (err) post({ type: "indicatorError", id, message: err });
}

scope.onmessage = async (ev: MessageEvent<ToWorker>) => {
  const msg = ev.data;
  switch (msg.type) {
    case "init": {
      latest ??= msg.initial;
      try {
        await init();
        const engine = await createEngineOffscreen(msg.canvas, msg.backend);
        const source: InputSource = msg.control
          ? new ControlBlockReader(msg.control)
          : { read: () => latest ?? msg.initial };
        loop = runLoop(
          engine,
          source,
          msg.text,
          "worker",
          (stats) => post({ type: "stats", stats }),
          (cursor) => post({ type: "cursor", cursor }),
          (r) => post({ type: "feedReport", ...r }),
          (state) => post({ type: "drawings", state }),
          {
            onHover: (time) => post({ type: "hover", time }),
            onView: (left, right) => post({ type: "view", left, right }),
          },
        );
        if (pendingLink !== null) loop.link(pendingLink);
        if (pendingView) loop.view(...pendingView);
        loop.setContinuous(continuous);
        loop.options(look);
        engineRef = engine;
        if (pendingData) loop.data(pendingData);
        pendingData = null;
        if (pendingFeed) loop.feed(pendingFeed);
        pendingFeed = null;
        for (const [id, spec] of indicators) indicator(id, spec);
        for (const c of pendingDrawing.splice(0)) drawing(c);
        post({ type: "ready", info: engine.info() as RendererInfo, catalog: catalogOf(engine), tools: toolCatalogOf(engine) });
      } catch (e) {
        post({ type: "error", message: String(e) });
      }
      break;
    }
    case "input":
      latest = msg.snapshot;
      break;
    case "continuous":
      continuous = msg.on;
      loop?.setContinuous(msg.on);
      break;
    case "data":
      pendingFeed = null;
      if (loop) loop.data(msg.command);
      else pendingData = msg.command;
      break;
    case "feed":
      if (loop) loop.feed(msg.spec);
      else {
        pendingFeed = msg.spec;
        if (msg.spec) pendingData = null;
      }
      break;
    case "live":
      // Before the engine is up there are no bars to update; the host sends again.
      loop?.live(msg.update);
      break;
    case "look":
      look = { ...look, ...msg.look };
      loop?.options(msg.look);
      break;
    case "indicator":
      if (msg.spec) indicators.set(msg.id, msg.spec);
      else indicators.delete(msg.id);
      indicator(msg.id, msg.spec);
      break;
    case "drawing":
      if (loop) drawing(msg.command);
      else pendingDrawing.push(msg.command);
      break;
    case "link":
      if (loop) loop.link(msg.time);
      else pendingLink = msg.time;
      break;
    case "view":
      if (loop) loop.view(msg.left, msg.right);
      else pendingView = [msg.left, msg.right];
      break;
    case "dispose":
      loop?.stop();
      loop = null;
      scope.close();
      break;
  }
};
