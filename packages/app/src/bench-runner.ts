// M0 go/no-go bench: runs every host × backend × main-thread-load combination with a
// spinning scene and synthetic pointer input, and aggregates the host's frame stats.
// Open the app with ?bench=1. Results are shown on screen and, under the dev server,
// saved to bench/results/ (see vite.config.ts).
import { createChart, type Backend, type FrameStats, type HostKind, type RendererInfo } from "@speedycharts/chart";

export interface BenchCase {
  host: HostKind;
  backend: Exclude<Backend, "auto">;
  jank: boolean;
}

export interface BenchResult extends BenchCase {
  ok: boolean;
  error?: string;
  info?: RendererInfo;
  sharedInput?: boolean;
  seconds: number;
  fps: number;
  intervalP50: number;
  /** Worst per-window p99 frame interval. */
  intervalP99Max: number;
  cpuP50: number;
  cpuP99Max: number;
  dropped: number;
  inputLatencyP50: number;
  inputLatencyP99Max: number;
}

export const BENCH_CASES: BenchCase[] = (["worker", "main"] as const).flatMap((host) =>
  (["webgpu", "webgl2"] as const).flatMap((backend) => [false, true].map((jank) => ({ host, backend, jank }))),
);

const WARMUP_MS = 2000;
const MEASURE_MS = 8000;
const JANK_EVERY_MS = 1000;
const JANK_BLOCK_MS = 200;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const median = (xs: number[]) => {
  if (xs.length === 0) return 0;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)] ?? 0;
};
const max = (xs: number[]) => (xs.length ? Math.max(...xs) : 0);

/** Moves a synthetic pointer in a circle over the element, ~120 events per second. */
function syntheticPointer(el: HTMLElement): () => void {
  let t = 0;
  const id = setInterval(() => {
    t += 1;
    const r = el.getBoundingClientRect();
    const x = r.left + r.width * (0.5 + 0.3 * Math.cos(t / 20));
    const y = r.top + r.height * (0.5 + 0.3 * Math.sin(t / 20));
    el.dispatchEvent(new PointerEvent("pointermove", { clientX: x, clientY: y, bubbles: true }));
  }, 8);
  return () => clearInterval(id);
}

function mainThreadJank(): () => void {
  const id = setInterval(() => {
    const end = performance.now() + JANK_BLOCK_MS;
    while (performance.now() < end) {
      // busy wait on purpose
    }
  }, JANK_EVERY_MS);
  return () => clearInterval(id);
}

export async function runCase(container: HTMLElement, c: BenchCase): Promise<BenchResult> {
  const windows: FrameStats[] = [];
  let measuring = false;
  const chart = createChart(container, {
    host: c.host,
    backend: c.backend,
    continuous: true,
    onStats: (s) => measuring && windows.push(s),
  });
  // A realistic scene: 10,000 synthetic daily candles with volume, crosshair following the pointer.
  chart.setSyntheticBars(10_000, 42);
  const base = { ...c, seconds: 0, fps: 0, intervalP50: 0, intervalP99Max: 0, cpuP50: 0, cpuP99Max: 0, dropped: 0, inputLatencyP50: 0, inputLatencyP99Max: 0 };
  let info: RendererInfo;
  try {
    info = await Promise.race([
      chart.ready,
      sleep(15000).then(() => Promise.reject(new Error("timed out starting the renderer"))),
    ]);
  } catch (e) {
    chart.destroy();
    return { ...base, ok: false, error: String(e) };
  }

  const canvas = container.querySelector("canvas") ?? container;
  const stopPointer = syntheticPointer(canvas);
  const stopJank = c.jank ? mainThreadJank() : () => {};
  await sleep(WARMUP_MS);
  measuring = true;
  await sleep(MEASURE_MS);
  measuring = false;
  stopJank();
  stopPointer();
  chart.destroy();
  await sleep(300);

  const w = windows.filter((s) => s.renderedFrames > 0);
  const lat = w.filter((s) => s.inputLatencyP50 > 0);
  return {
    ...base,
    ok: w.length > 0,
    error: w.length > 0 ? undefined : "no frames were rendered (is the window visible?)",
    info,
    sharedInput: chart.sharedInput,
    seconds: MEASURE_MS / 1000,
    fps: median(w.map((s) => s.fps)),
    intervalP50: median(w.map((s) => s.intervalP50)),
    intervalP99Max: max(w.map((s) => s.intervalP99)),
    cpuP50: median(w.map((s) => s.cpuP50)),
    cpuP99Max: max(w.map((s) => s.cpuP99)),
    dropped: w.reduce((a, s) => a + s.dropped, 0),
    inputLatencyP50: median(lat.map((s) => s.inputLatencyP50)),
    inputLatencyP99Max: max(lat.map((s) => s.inputLatencyP99)),
  };
}

export interface BenchReport {
  startedAt: string;
  userAgent: string;
  crossOriginIsolated: boolean;
  devicePixelRatio: number;
  viewport: { width: number; height: number };
  results: BenchResult[];
}

export async function saveReport(report: BenchReport): Promise<string | null> {
  try {
    const res = await fetch("/__bench", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(report, null, 2),
    });
    if (!res.ok) return null;
    const body = (await res.json()) as { file?: string };
    return body.file ?? null;
  } catch {
    return null;
  }
}
