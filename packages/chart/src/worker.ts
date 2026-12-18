/// <reference lib="webworker" />
// WorkerHost: the engine and its frame loop live here, away from the page's main thread.
import { ControlBlockReader, type InputSnapshot } from "./control-block";
import { runLoop, type InputSource, type LoopHandle } from "./loop";
import type { FromWorker, RendererInfo, ToWorker } from "./protocol";
import init, { createEngineOffscreen } from "./wasm/fastchart_wasm.js";

const scope = self as unknown as DedicatedWorkerGlobalScope;
const post = (m: FromWorker) => scope.postMessage(m);

let loop: LoopHandle | null = null;
let latest: InputSnapshot | null = null; // used only without SharedArrayBuffer
let continuous = false; // may arrive before the engine is ready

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
        loop = runLoop(engine, source, "worker", (stats) => post({ type: "stats", stats }));
        loop.setContinuous(continuous);
        post({ type: "ready", info: engine.info() as RendererInfo });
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
    case "dispose":
      loop?.stop();
      loop = null;
      scope.close();
      break;
  }
};
