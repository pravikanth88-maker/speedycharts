// The frame loop shared by both hosts. It reads the latest input, lets the engine
// decide whether to draw, and records timing. The engine does no GPU work when idle.
import { absNow, type InputSnapshot } from "./control-block";
import { StatsCollector, type FrameStats } from "./stats";
import type { ChartEngine } from "./wasm/fastchart_wasm.js";

export interface InputSource {
  read(): InputSnapshot;
}

export interface LoopHandle {
  setContinuous(on: boolean): void;
  stop(): void;
}

type Raf = (cb: (t: number) => void) => number;
type CancelRaf = (id: number) => void;

function frameScheduler(): { raf: Raf; cancel: CancelRaf } {
  const g = globalThis as unknown as { requestAnimationFrame?: Raf; cancelAnimationFrame?: CancelRaf };
  if (typeof g.requestAnimationFrame === "function" && typeof g.cancelAnimationFrame === "function") {
    return { raf: g.requestAnimationFrame.bind(globalThis), cancel: g.cancelAnimationFrame.bind(globalThis) };
  }
  // Very old engines without rAF in workers: approximate 60 Hz.
  return {
    raf: (cb) => setTimeout(() => cb(performance.now()), 16) as unknown as number,
    cancel: (id) => clearTimeout(id),
  };
}

export function runLoop(
  engine: ChartEngine,
  input: InputSource,
  host: FrameStats["host"],
  report: (s: FrameStats) => void,
): LoopHandle {
  const { raf, cancel } = frameScheduler();
  const stats = new StatsCollector(host);
  let lastSeq = -1;
  let pendingEventTime: number | null = null;
  let running = true;
  let id = 0;

  const tick = (now: number) => {
    if (!running) return;
    const snap = input.read();
    if (snap.seq !== lastSeq) {
      lastSeq = snap.seq;
      engine.setInput(snap.pointerX, snap.pointerY, snap.inside, snap.buttons, snap.cssWidth, snap.cssHeight, snap.dpr);
      if (snap.eventTime > 0) pendingEventTime = snap.eventTime;
    }

    const t0 = performance.now();
    let rendered = false;
    try {
      rendered = engine.frame(now);
    } catch (e) {
      // Device loss and surface errors surface here; keep the loop alive to report them.
      console.warn("fastchart frame failed:", e);
    }
    const cpu = performance.now() - t0;

    let latency: number | null = null;
    if (rendered && pendingEventTime !== null) {
      latency = absNow() - pendingEventTime;
      pendingEventTime = null;
    }
    stats.frame(now, rendered, cpu, latency);
    const s = stats.take(now, 500, engine.deviceLost() ?? null);
    if (s) report(s);
    id = raf(tick);
  };
  id = raf(tick);

  return {
    setContinuous: (on) => engine.setContinuous(on),
    stop: () => {
      running = false;
      cancel(id);
    },
  };
}
