// @speedycharts/chart: create a chart in a container element.
//
// Two hosts run the same WASM engine:
// - "worker" (default): rendering in a Web Worker via OffscreenCanvas, so main-thread
//   work (React, layout, GC) cannot delay chart frames.
// - "main": rendering on the main thread; the fallback if a platform can't do the worker path.
//
// Each chart has two stacked canvases: the GPU canvas, and a 2D text layer on top for
// axis labels and the legend (docs/ARCHITECTURE.md 6.3, phase 1).
import {
  absNow,
  CONTROL_BLOCK_BYTES,
  ControlBlockReader,
  ControlBlockWriter,
  emptySnapshot,
  type InputSnapshot,
} from "./control-block";
import { applyData, runLoop, type LoopHandle } from "./loop";
import type { Backend, BarData, DataCommand, FromWorker, RendererInfo, ToWorker } from "./protocol";
import type { FrameStats } from "./stats";

export type { Backend, BarData, FrameStats, RendererInfo };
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
  /** Show these bars. The arrays are transferred to the chart and become unusable here. */
  setBars(data: BarData): void;
  /** Show a reproducible synthetic daily series. */
  setSyntheticBars(count: number, seed?: number): void;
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
  /** x of the last pointer event while the primary button is down, for drag totals. */
  private dragFromX: number | null = null;
  private readonly ro: ResizeObserver;
  private readonly off: Array<() => void> = [];

  constructor(
    private readonly el: HTMLElement,
    private readonly publish: (s: InputSnapshot) => void,
  ) {
    const rect = el.getBoundingClientRect();
    this.snap = { ...this.snap, cssWidth: rect.width || 1, cssHeight: rect.height || 1, dpr: devicePixelRatio || 1 };

    const on = <K extends keyof HTMLElementEventMap>(
      type: K,
      fn: (e: HTMLElementEventMap[K]) => void,
      opts?: AddEventListenerOptions,
    ) => {
      el.addEventListener(type, fn, opts);
      this.off.push(() => el.removeEventListener(type, fn, opts));
    };
    on("pointermove", (e) => this.pointer(e, true));
    on("pointerdown", (e) => {
      el.setPointerCapture(e.pointerId);
      if (e.button === 0) this.dragFromX = e.clientX;
      this.pointer(e, true);
    });
    on("pointerup", (e) => {
      this.pointer(e, true);
      if (e.button === 0) this.dragFromX = null;
    });
    on("pointercancel", (e) => {
      this.pointer(e, false);
      this.dragFromX = null;
    });
    on("pointerleave", (e) => this.pointer(e, false));
    on(
      "wheel",
      (e) => {
        e.preventDefault(); // the chart zooms; the page must not scroll
        const scale = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1;
        this.set({ wheelTotal: this.snap.wheelTotal + e.deltaY * scale, eventTime: performance.timeOrigin + e.timeStamp });
      },
      { passive: false },
    );
    on("dblclick", (e) => this.set({ doubleClicks: this.snap.doubleClicks + 1, eventTime: performance.timeOrigin + e.timeStamp }));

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

  private pointer(e: PointerEvent, inside: boolean) {
    const r = this.el.getBoundingClientRect();
    let dragTotalX = this.snap.dragTotalX;
    if (this.dragFromX !== null) {
      dragTotalX += e.clientX - this.dragFromX;
      this.dragFromX = e.clientX;
    }
    this.set({
      dragTotalX,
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

  const wrap = document.createElement("div");
  wrap.style.cssText = "position:relative;width:100%;height:100%;overflow:hidden;";
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "position:absolute;inset:0;display:block;width:100%;height:100%;touch-action:none;cursor:crosshair;";
  const text = document.createElement("canvas");
  text.style.cssText = "position:absolute;inset:0;display:block;width:100%;height:100%;pointer-events:none;";
  wrap.append(canvas, text);
  container.appendChild(wrap);

  return host === "worker" ? workerHost(wrap, canvas, text, backend, opts) : mainThreadHost(wrap, canvas, text, backend, opts);
}

function transferables(d: BarData): Transferable[] {
  return [d.time, d.open, d.high, d.low, d.close, d.volume].map((a) => a.buffer as ArrayBuffer);
}

function workerHost(
  wrap: HTMLElement,
  canvas: HTMLCanvasElement,
  text: HTMLCanvasElement,
  backend: Backend,
  opts: ChartOptions,
): ChartHandle {
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "SpeedyCharts" });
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
  const offText = text.transferControlToOffscreen();
  const ready = new Promise<RendererInfo>((resolve, reject) => {
    worker.onmessage = (ev: MessageEvent<FromWorker>) => {
      const m = ev.data;
      if (m.type === "ready") resolve(m.info);
      else if (m.type === "error") reject(new Error(m.message));
      else if (m.type === "stats") opts.onStats?.(m.stats);
    };
    worker.onerror = (e) => reject(new Error(e.message || "worker failed to start"));
  });
  send({ type: "init", canvas: offscreen, text: offText, backend, control, initial }, [offscreen, offText]);
  if (opts.continuous) send({ type: "continuous", on: true });

  const data = (command: DataCommand) =>
    send({ type: "data", command }, command.type === "bars" ? transferables(command.data) : []);

  return {
    host: "worker",
    ready,
    sharedInput: shared,
    setBars: (d) => data({ type: "bars", data: d }),
    setSyntheticBars: (count, seed = 1) => data({ type: "synthetic", count, seed }),
    setContinuous: (on) => send({ type: "continuous", on }),
    destroy: () => {
      send({ type: "dispose" });
      tracker.dispose();
      wrap.remove();
      // Give the worker a moment to stop its loop, then make sure it is gone.
      setTimeout(() => worker.terminate(), 100);
    },
  };
}

function mainThreadHost(
  wrap: HTMLElement,
  canvas: HTMLCanvasElement,
  text: HTMLCanvasElement,
  backend: Backend,
  opts: ChartOptions,
): ChartHandle {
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
  let pendingData: DataCommand | null = null;
  let destroyed = false;

  const ready = (async () => {
    const wasm = await import("./wasm/speedycharts_wasm.js");
    await wasm.default();
    const engine = await wasm.createEngineCanvas(canvas, backend);
    if (destroyed) {
      engine.free();
      throw new Error("chart destroyed during start-up");
    }
    if (pendingData) applyData(engine, pendingData);
    pendingData = null;
    loop = runLoop(engine, reader ?? { read: () => latest }, text, "main", (s) => opts.onStats?.(s));
    loop.setContinuous(continuous);
    return engine.info() as RendererInfo;
  })();

  const data = (command: DataCommand) => {
    if (loop) loop.data(command);
    else pendingData = command;
  };

  return {
    host: "main",
    ready,
    sharedInput: shared,
    setBars: (d) => data({ type: "bars", data: d }),
    setSyntheticBars: (count, seed = 1) => data({ type: "synthetic", count, seed }),
    setContinuous: (on) => {
      continuous = on;
      loop?.setContinuous(on);
    },
    destroy: () => {
      destroyed = true;
      loop?.stop();
      tracker.dispose();
      wrap.remove();
    },
  };
}

export { absNow };
