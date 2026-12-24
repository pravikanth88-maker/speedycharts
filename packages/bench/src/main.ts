// The same bars and the same wheel and pointer events for each library, one after another
// (method: bench/RESULTS.md). Keep the window visible and leave the mouse alone.
import { createChart as speedy, type FrameStats } from "@speedycharts/chart";
import { CandlestickSeries, createChart as lightweight, HistogramSeries, type UTCTimestamp } from "lightweight-charts";

const SIZES = [10_000, 100_000, 1_000_000];
const SECONDS = 5;

interface Columns {
  time: Float64Array;
  open: Float64Array;
  high: Float64Array;
  low: Float64Array;
  close: Float64Array;
  volume: Float64Array;
}

/** One-minute bars of a repeatable random walk. */
function makeBars(n: number): Columns {
  let seed = 42;
  const random = () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };
  const col = () => new Float64Array(n);
  const b: Columns = { time: col(), open: col(), high: col(), low: col(), close: col(), volume: col() };
  let p = 1000;
  for (let i = 0; i < n; i++) {
    const o = p;
    p = Math.max(1, p * (1 + (random() - 0.5) * 0.002));
    b.time[i] = 1_500_000_000 - (1_500_000_000 % 60) + i * 60;
    b.open[i] = o;
    b.close[i] = p;
    b.high[i] = Math.max(o, p) * (1 + random() * 0.0005);
    b.low[i] = Math.min(o, p) * (1 - random() * 0.0005);
    b.volume[i] = Math.round(random() * 1000) + 1;
  }
  return b;
}

interface Running {
  /** Resolves when the bars are on the chart. */
  shown: Promise<unknown>;
  /** Where input events go. */
  target: () => Element;
  stats: FrameStats[];
  /** Bars across the plot now. */
  across: () => number;
  destroy: () => void;
}

// The libraries' own frame callbacks are timed: lightweight-charts draws in one.
const nativeFrame = window.requestAnimationFrame.bind(window);
let inCallbacks = 0;
window.requestAnimationFrame = (callback) =>
  nativeFrame((t) => {
    const began = performance.now();
    try {
      callback(t);
    } finally {
      inCallbacks += performance.now() - began;
    }
  });
const frame = () => new Promise<number>((r) => nativeFrame(r));
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

const LIBRARIES: Record<string, (el: HTMLElement, b: Columns) => Running> = {
  SpeedyCharts(el, b) {
    const stats: FrameStats[] = [];
    let across = 0;
    const chart = speedy(el, { look: { theme: "dark", volume: "overlay" }, onStats: (s) => stats.push(s), onView: (l, r) => (across = (r - l) / 60) });
    chart.setBars({ symbol: "BENCH", detail: "1m", utcOffsetSecs: 0, ...b });
    // The worker answers in order: once it has answered, the bars are in.
    return { shown: chart.ready.then(() => chart.flowStats()), target: () => el.querySelector("canvas") ?? el, stats, across: () => across, destroy: () => chart.destroy() };
  },
  "lightweight-charts"(el, b) {
    const chart = lightweight(el, { autoSize: true, layout: { background: { color: "#131722" }, textColor: "#d5d9e2" } });
    const t = (i: number) => b.time[i] as UTCTimestamp;
    const rows = Array.from(b.time, (_, i) => ({ time: t(i), open: b.open[i]!, high: b.high[i]!, low: b.low[i]!, close: b.close[i]! }));
    chart.addSeries(CandlestickSeries).setData(rows);
    const volume = chart.addSeries(HistogramSeries, { priceScaleId: "" });
    volume.priceScale().applyOptions({ scaleMargins: { top: 0.8, bottom: 0 } });
    volume.setData(rows.map((r, i) => ({ time: r.time, value: b.volume[i]! })));
    return { shown: Promise.resolve(), target: () => el.querySelector("canvas") ?? el, stats: [], across: () => {
      const v = chart.timeScale().getVisibleLogicalRange();
      return v ? v.to - v.from : 0;
    }, destroy: () => chart.remove() };
  },
};

const at = (xs: number[], q: number) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.floor(s.length * q))]! : NaN;
};

interface Row {
  library: string;
  bars: number;
  /** From creating the chart to the frame after its bars are shown. */
  openMs: number;
  intervalP50: number;
  intervalP99: number;
  /** The most bars across the plot while zooming. */
  widest: number;
  /** Time the page is busy with the library in each frame: input handlers and frame callbacks. */
  pageP50: number;
  pageP99: number;
  /** Time the engine works on each frame, in its worker. */
  engineP50?: number;
  engineP99?: number;
}

async function measure(library: string, bars: number, el: HTMLElement): Promise<Row> {
  const data = makeBars(bars);
  await sleep(300);
  const t0 = performance.now();
  const run = LIBRARIES[library]!(el, data);
  await run.shown;
  await frame();
  await frame();
  const openMs = performance.now() - t0;
  await sleep(500);

  const target = run.target();
  const r = target.getBoundingClientRect();
  const intervals: number[] = [];
  const page: number[] = [];
  let widest = 0;
  run.stats.length = 0;
  const start = await frame();
  let last = start;
  for (let i = 0; last - start < SECONDS * 1000; i++) {
    const [clientX, clientY] = [r.left + r.width * (0.5 + 0.3 * Math.cos(i / 20)), r.top + r.height * (0.4 + 0.2 * Math.sin(i / 20))];
    inCallbacks = 0;
    const began = performance.now();
    target.dispatchEvent(new PointerEvent("pointermove", { clientX, clientY, bubbles: true }));
    target.dispatchEvent(new MouseEvent("mousemove", { clientX, clientY, bubbles: true }));
    // Out for 1.25 s, in for 1.25 s, with a sideways push.
    const out = Math.floor((last - start) / 1250) % 2 === 0;
    target.dispatchEvent(new WheelEvent("wheel", { deltaY: out ? 60 : -60, deltaX: 8, clientX, clientY, bubbles: true, cancelable: true }));
    const handlers = performance.now() - began;
    const now = await frame();
    // Whatever the input asked for has been drawn by now, or runs in the callbacks just timed.
    page.push(handlers + inCallbacks);
    widest = Math.max(widest, run.across());
    intervals.push(now - last);
    last = now;
  }
  await sleep(300);
  const stats = run.stats.filter((s) => s.renderedFrames > 0);
  // Both must have moved, or there is nothing to compare.
  if (library === "SpeedyCharts" && !stats.length) throw new Error("SpeedyCharts drew nothing: the input did not reach it");
  run.destroy();
  el.replaceChildren();
  return {
    library,
    bars,
    openMs,
    widest: Math.round(widest),
    intervalP50: at(intervals, 0.5),
    intervalP99: at(intervals, 0.99),
    pageP50: at(page, 0.5),
    pageP99: at(page, 0.99),
    ...(stats.length && { engineP50: at(stats.map((s) => s.cpuP50), 0.5), engineP99: Math.max(...stats.map((s) => s.cpuP99)) }),
  };
}

const status = document.getElementById("status")!;
const table = document.getElementById("table") as HTMLTableElement;
const box = document.getElementById("chart")!;
const cells = (tag: "th" | "td", texts: string[]) => {
  const tr = document.createElement("tr");
  tr.append(...texts.map((t) => Object.assign(document.createElement(tag), { textContent: t })));
  table.append(tr);
};
const ms = (v?: number) => (v === undefined ? "" : v.toFixed(2));

cells("th", ["Library", "Bars", "Open, ms", "Widest view, bars", "Frame p50", "Frame p99", "Page p50", "Page p99", "Engine p50", "Engine p99"]);
const rows: Row[] = [];
// One of each first, unmeasured, so that nobody pays for loading code.
for (const lib of Object.keys(LIBRARIES)) {
  const w = LIBRARIES[lib]!(box, makeBars(1000));
  await w.shown;
  await sleep(300);
  w.destroy();
  box.replaceChildren();
}
for (const bars of SIZES) {
  for (const lib of Object.keys(LIBRARIES)) {
    status.textContent = `${lib}, ${bars.toLocaleString()} bars…`;
    const row = await measure(lib, bars, box);
    rows.push(row);
    cells("td", [lib, bars.toLocaleString(), row.openMs.toFixed(0), row.widest.toLocaleString(), ms(row.intervalP50), ms(row.intervalP99), ms(row.pageP50), ms(row.pageP99), ms(row.engineP50), ms(row.engineP99)]);
  }
}
document.getElementById("json")!.textContent = JSON.stringify({ at: new Date().toISOString(), dpr: devicePixelRatio, isolated: crossOriginIsolated, rows }, null, 1);
status.textContent = "Done";
