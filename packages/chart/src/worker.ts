/// <reference lib="webworker" />
// WorkerHost: the engine and its frame loop live here, away from the page's main thread.
import { ControlBlockReader, type InputSnapshot } from "./control-block";
import { applyIndicator, applySymbol, describeBar, catalogOf, runLoop, toolCatalogOf, type InputSource, type LoopHandle } from "./loop";
import type {
  ChartLook,
  DataCommand,
  DrawingCommand,
  Answer,
  BarColumns,
  PlanOverlay,
  ChartMark,
  FeedSpec,
  FlowData,
  FromWorker,
  HoverInfo,
  IndicatorSpec,
  PriceLine,
  RendererInfo,
  ToWorker,
} from "./protocol";
import init, { createEngineOffscreen, type ChartEngine } from "./wasm/speedycharts_wasm.js";

/** One chart's side of the conversation: the worker's own scope, or a port in a shared worker. */
interface Port {
  postMessage(m: FromWorker, transfer?: Transferable[]): void;
  onmessage: ((ev: MessageEvent<ToWorker>) => unknown) | null;
  close(): void;
}

// Engines start one after the other, so they find the GPU device of the first.
let turn: Promise<unknown> = Promise.resolve();
function inTurn<T>(f: () => Promise<T>): Promise<T> {
  const p = turn.then(f);
  turn = p.catch(() => {});
  return p;
}

function serve(port: Port) {
  const post = (m: FromWorker) => port.postMessage(m);

  let disposed = false;
  let paused = false;
  let loop: LoopHandle | null = null;
  let latest: InputSnapshot | null = null; // used only without SharedArrayBuffer
  // Settings and data can arrive before the engine is ready.
  let continuous = false;
  let pendingData: DataCommand | null = null;
  let pendingFeed: FeedSpec | null = null;
  let pendingPlan: PlanOverlay | null = null;
  let pendingProfileBars: BarColumns | null = null;
  let pendingMarks: ChartMark[] | null = null;
  let pendingPriceLines: PriceLine[] | null = null;
  let look: ChartLook = {};
  let engineRef: ChartEngine | null = null;
  const indicators = new Map<number, IndicatorSpec>();
  // Drawing commands sent before the engine was ready, in order.
  const pendingDrawing: DrawingCommand[] = [];
  let tapeOn = false;
  let pendingFlow: FlowData[] = [];
  const pendingSymbols: Array<[string, BarColumns, boolean]> = [];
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

  port.onmessage = async (ev: MessageEvent<ToWorker>) => {
    const msg = ev.data;
    switch (msg.type) {
      case "init": {
        latest ??= msg.initial;
        try {
          const engine = await inTurn(async () => {
            await init();
            return createEngineOffscreen(msg.canvas, msg.backend);
          });
          if (disposed) {
            engine.free();
            return;
          }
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
              onHover: (time, info) => post({ type: "hover", time, info }),
              onView: (left, right) => post({ type: "view", left, right }),
            },
            msg.canvas,
            (tape) => post({ type: "tape", tape }),
          );
          loop.tape(tapeOn);
          if (pendingLink !== null) loop.link(pendingLink);
          if (pendingView) loop.view(...pendingView);
          loop.setContinuous(continuous);
          loop.setPaused(paused);
          loop.options(look);
          engineRef = engine;
          if (pendingData) loop.data(pendingData);
          pendingData = null;
          if (pendingFeed) loop.feed(pendingFeed);
          pendingFeed = null;
          if (pendingPlan) loop.plan(pendingPlan);
          pendingPlan = null;
          if (pendingProfileBars) loop.profileBars(pendingProfileBars);
          pendingProfileBars = null;
          for (const d of pendingFlow.splice(0)) loop.flow(d);
          if (pendingMarks) loop.marks(pendingMarks);
          pendingMarks = null;
          if (pendingPriceLines) loop.priceLines(pendingPriceLines);
          pendingPriceLines = null;
          for (const [name, bars, tail] of pendingSymbols.splice(0)) applySymbol(engine, name, bars, tail);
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
      case "pause":
        paused = msg.on;
        loop?.setPaused(paused);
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
      case "describe":
        post({ type: "described", id: msg.id, bar: engineRef ? describeBar(engineRef, msg.time, msg.step) : null });
        break;
      case "ask": {
        const answer = (value: Answer, error?: string) =>
          port.postMessage({ type: "answer", id: msg.id, value, error } satisfies FromWorker, value instanceof ImageBitmap ? [value] : []);
        if (!loop) answer(null, "the chart is still starting");
        else loop.ask(msg.question).then(answer, (e: unknown) => answer(null, String(e)));
        break;
      }
      case "plan":
        if (loop) loop.plan(msg.plan);
        else pendingPlan = msg.plan;
        break;
      case "profileBars":
        if (loop) loop.profileBars(msg.bars);
        else pendingProfileBars = msg.bars;
        break;
      case "flow":
        if (loop) loop.flow(msg.data);
        else pendingFlow.push(msg.data);
        break;
      case "tape":
        tapeOn = msg.on;
        loop?.tape(msg.on);
        break;
      case "marks":
        if (loop) loop.marks(msg.marks);
        else pendingMarks = msg.marks;
        break;
      case "priceLines":
        if (loop) loop.priceLines(msg.lines);
        else pendingPriceLines = msg.lines;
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
      case "symbol":
        if (engineRef) applySymbol(engineRef, msg.name, msg.bars, msg.tail);
        else pendingSymbols.push([msg.name, msg.bars, msg.tail]);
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
        disposed = true;
        loop?.stop();
        loop = null;
        // Other charts may go on in this worker.
        engineRef?.free();
        engineRef = null;
        port.close();
        break;
    }
    // Whatever it was, it may show; "wake" itself is nothing more than this.
    loop?.wake();
  };
}

const scope = self as unknown as DedicatedWorkerGlobalScope;
scope.onmessage = (ev: MessageEvent<ToWorker | { type: "connect"; port: MessagePort }>) => {
  // A worker for several charts gets a port for each; else it belongs to one chart.
  if (ev.data.type === "connect") return serve(ev.data.port as Port);
  serve(scope as Port);
  scope.onmessage!(ev as MessageEvent<ToWorker>);
};
