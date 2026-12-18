// @fastchart/chart: create a chart in a container element.
//
// Two hosts run the same WASM engine:
// - "worker" (default): rendering in a Web Worker via OffscreenCanvas, so main-thread
//   work (React, layout, GC) cannot delay chart frames.
// - "main": rendering on the main thread; the fallback if a platform can't do the worker path.
import {
  absNow,
  CONTROL_BLOCK_BYTES,
  ControlBlockReader,
  ControlBlockWriter,
  emptySnapshot,
  type InputSnapshot,
} from "./control-block";
import { runLoop, type LoopHandle } from "./loop";
import type { Backend, FromWorker, RendererInfo, ToWorker } from "./protocol";
import type { FrameStats } from "./stats";

export type { Backend, FrameStats, RendererInfo };
export type HostKind = "worker" | "main";

export interface ChartOptions {
  host?: HostKind;
  backend?: Backend;
  /** Render every frame instead of only when something changes (for measuring frame pacing). */
  continuous?: boolean;
  onStats?: (s: FrameStats) => void;
}

export interface ChartHandle {
  readonly host: HostKind;
  /** Resolves when the GPU is initialised, with the backend actually in use. */
  readonly ready: Promise<RendererInfo>;
  /** Whether input travels through shared memory (true) or messages (false). */
  readonly sharedInput: boolean;
  setContinuous(on: boolean): void;
  destroy(): void;
}

/** True when the page may use SharedArrayBuffer (needs COOP/COEP headers). */
export function sharedMemoryAvailable(): boolean {
  return typeof SharedArrayBuffer !== "undefined" && globalThis.crossOriginIsolated === true;
}

/** Tracks DOM input and canvas size, and publishes snapshots to the host. */
class InputTracker {
  private snap: InputSnapshot = emptySnapshot();
  private readonly ro: ResizeObserver;
  private readonly off: Array<() => void> = [];

  constructor(
    private readonly el: HTMLElement,
    private readonly publish: (s: InputSnapshot) => void,
  ) {
    const rect = el.getBoundingClientRect();
    this.snap = { ...this.snap, cssWidth: rect.width || 1, cssHeight: rect.height || 1, dpr: devicePixelRatio || 1 };

    const onMove = (e: PointerEvent) => this.update(e, true);
    const onLeave = (e: PointerEvent) => this.update(e, false);
    const onButtons = (e: PointerEvent) => this.update(e, true);
    el.addEventListener("pointermove", onMove);
    el.addEventListener("pointerdown", onButtons);
    el.addEventListener("pointerup", onButtons);
    el.addEventListener("pointerleave", onLeave);
    this.off.push(
      () => el.removeEventListener("pointermove", onMove),
      () => el.removeEventListener("pointerdown", onButtons),
      () => el.removeEventListener("pointerup", onButtons),
      () => el.removeEventListener("pointerleave", onLeave),
    );

    this.ro = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      if (!entry) return;
      const box = entry.contentBoxSize[0];
      const w = box ? box.inlineSize : entry.contentRect.width;
      const h = box ? box.blockSize : entry.contentRect.height;
      this.set({ cssWidth: Math.max(1, w), cssHeight: Math.max(1, h), dpr: devicePixelRatio || 1, eventTime: 0 });
    });
    this.ro.observe(el);
  }

  current(): InputSnapshot {
    return this.snap;
  }

  private update(e: PointerEvent, inside: boolean) {
    const r = this.el.getBoundingClientRect();
    this.set({
      pointerX: e.clientX - r.left,
      pointerY: e.clientY - r.top,
      buttons: e.buttons,
      inside,
      // Convert the event's own timestamp to absolute time, so latency includes event dispatch.
      eventTime: performance.timeOrigin + e.timeStamp,
    });
  }

  private set(patch: Partial<InputSnapshot>) {
    this.snap = { ...this.snap, ...patch, seq: this.snap.seq + 2 };
    this.publish(this.snap);
  }

  dispose() {
    this.ro.disconnect();
    for (const f of this.off) f();
  }
}

export function createChart(container: HTMLElement, opts: ChartOptions = {}): ChartHandle {
  const host: HostKind = opts.host ?? "worker";
  const backend: Backend = opts.backend ?? "auto";

  const canvas = document.createElement("canvas");
  canvas.style.cssText = "display:block;width:100%;height:100%;touch-action:none;";
  container.appendChild(canvas);

  return host === "worker" ? workerHost(canvas, backend, opts) : mainThreadHost(canvas, backend, opts);
}

function workerHost(canvas: HTMLCanvasElement, backend: Backend, opts: ChartOptions): ChartHandle {
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "fastchart" });
  const send = (m: ToWorker, transfer: Transferable[] = []) => worker.postMessage(m, transfer);

  const shared = sharedMemoryAvailable();
  const control = shared ? new SharedArrayBuffer(CONTROL_BLOCK_BYTES) : null;
  const writer = control ? new ControlBlockWriter(control) : null;

  // Without shared memory, coalesce input to at most one message per main-thread frame.
  let pending: InputSnapshot | null = null;
  let flushScheduled = false;
  const publish = (s: InputSnapshot) => {
    if (writer) {
      writer.write(s);
      return;
    }
    pending = s;
    if (!flushScheduled) {
      flushScheduled = true;
      requestAnimationFrame(() => {
        flushScheduled = false;
        if (pending) send({ type: "input", snapshot: pending });
        pending = null;
      });
    }
  };

  const tracker = new InputTracker(canvas, publish);
  const initial = tracker.current();
  writer?.write(initial);

  const offscreen = canvas.transferControlToOffscreen();
  const ready = new Promise<RendererInfo>((resolve, reject) => {
    worker.onmessage = (ev: MessageEvent<FromWorker>) => {
      const m = ev.data;
      if (m.type === "ready") resolve(m.info);
      else if (m.type === "error") reject(new Error(m.message));
      else if (m.type === "stats") opts.onStats?.(m.stats);
    };
    worker.onerror = (e) => reject(new Error(e.message || "worker failed to start"));
  });
  send({ type: "init", canvas: offscreen, backend, control, initial }, [offscreen]);
  if (opts.continuous) send({ type: "continuous", on: true });

  return {
    host: "worker",
    ready,
    sharedInput: shared,
    setContinuous: (on) => send({ type: "continuous", on }),
    destroy: () => {
      send({ type: "dispose" });
      tracker.dispose();
      canvas.remove();
      // Give the worker a moment to stop its loop, then make sure it is gone.
      setTimeout(() => worker.terminate(), 100);
    },
  };
}

function mainThreadHost(canvas: HTMLCanvasElement, backend: Backend, opts: ChartOptions): ChartHandle {
  // Same input path as the worker host when shared memory exists, so measurements compare like with like.
  const shared = sharedMemoryAvailable();
  const control = shared ? new SharedArrayBuffer(CONTROL_BLOCK_BYTES) : null;
  const writer = control ? new ControlBlockWriter(control) : null;
  const reader = control ? new ControlBlockReader(control) : null;
  let latest: InputSnapshot = emptySnapshot();
  const tracker = new InputTracker(canvas, (s) => {
    latest = s;
    writer?.write(s);
  });
  latest = tracker.current();
  writer?.write(latest);

  let loop: LoopHandle | null = null;
  let continuous = opts.continuous ?? false;
  let destroyed = false;

  const ready = (async () => {
    const wasm = await import("./wasm/fastchart_wasm.js");
    await wasm.default();
    const engine = await wasm.createEngineCanvas(canvas, backend);
    if (destroyed) {
      engine.free();
      throw new Error("chart destroyed during start-up");
    }
    loop = runLoop(engine, reader ?? { read: () => latest }, "main", (s) => opts.onStats?.(s));
    loop.setContinuous(continuous);
    return engine.info() as RendererInfo;
  })();

  return {
    host: "main",
    ready,
    sharedInput: shared,
    setContinuous: (on) => {
      continuous = on;
      loop?.setContinuous(on);
    },
    destroy: () => {
      destroyed = true;
      loop?.stop();
      tracker.dispose();
      canvas.remove();
    },
  };
}

export { absNow };
