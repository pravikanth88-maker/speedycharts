// Replay stories: an analysis as it was made, then bar by bar what really happened.
import type { BarData } from "@speedycharts/chart";
import { latest, levelStatus, type Analysis } from "./analysis";
import type { Basis } from "./series";

export interface StoryEvent {
  /** Bars shown when it happens. */
  shown: number;
  text: string;
  good: boolean;
}

export interface Story {
  title: string;
  /** "RELIANCE · 1d · saved 15 Dec 2026" */
  subtitle: string;
  /** Bars known when the analysis was saved, and all bars. */
  start: number;
  end: number;
  /** Close on the last known bar: moves are measured from it. */
  from: number;
  events: StoryEvent[];
  /** Closing lines. */
  summary: string[];
}

export interface StoryStep {
  shown: number;
  /** How long it stays on screen, in seconds. */
  secs: number;
  event: StoryEvent | null;
  /** The closing frame. */
  end: boolean;
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** A bar's date (and time, on intraday bars) in the exchange's own clock. */
export function barDate(time: number, offset: number, intraday: boolean): string {
  const d = new Date((time + offset) * 1000);
  const date = `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
  return intraday ? `${date} ${d.toISOString().slice(11, 16)}` : date;
}

const price = (v: number) => v.toLocaleString(undefined, { maximumFractionDigits: 2 });
const percent = (v: number) => `${v >= 0 ? "+" : ""}${(v * 100).toFixed(1)}%`;
const NAMES = { target: "Target", stop: "Stop", invalidation: "Invalidation" };

export function isIntraday(time: Float64Array): boolean {
  const n = time.length;
  return n > 1 && time[n - 1]! - time[n - 2]! < 80_000;
}

/** The number of bars up to and including time `t`. */
export function countUpTo(time: Float64Array, t: number): number {
  let lo = 0;
  let hi = time.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (time[mid]! <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The story of revision `at`, on bars and basis as shown. */
export function buildStory(a: Analysis, at: number, bars: BarData, basis: Basis): Story {
  const r = a.revisions[at] ?? latest(a);
  const start = countUpTo(bars.time, r.lastBar.time);
  const end = bars.time.length;
  if (start < 1) throw new Error("The chart's data starts after this analysis was made");
  if (start >= end) throw new Error("There are no newer bars yet: nothing has happened since this analysis");
  const from = bars.close[start - 1]!;
  const intraday = isIntraday(bars.time);
  const date = (t: number) => barDate(t, bars.utcOffsetSecs, intraday);
  // Levels set in an earlier revision may be long done: only news belongs in the story.
  const levels = levelStatus(a, at, bars, basis).filter((s) => s.when === null || s.when > r.lastBar.time);
  const label = (s: (typeof levels)[number]) => {
    const near = from < s.low ? s.low : from > s.high ? s.high : s.low;
    return `${s.name || NAMES[s.level.kind]} ${price(near)}`;
  };
  const events = levels
    .filter((s) => s.state === "hit" || s.state === "broken")
    .map((s) => ({ shown: countUpTo(bars.time, s.when!), text: `${label(s)} ${s.state === "hit" ? "reached" : "broken"}`, good: s.state === "hit" }))
    .sort((x, y) => x.shown - y.shown);
  let hi = -Infinity;
  let lo = Infinity;
  for (let i = start; i < end; i++) {
    hi = Math.max(hi, bars.high[i]!);
    lo = Math.min(lo, bars.low[i]!);
  }
  const last = bars.close[end - 1]!;
  const summary = [
    `${price(from)} → ${price(last)} (${percent(last / from - 1)}) in ${end - start} bars`,
    `Highest ${price(hi)} (${percent(hi / from - 1)}), lowest ${price(lo)} (${percent(lo / from - 1)})`,
    ...levels.map((s) => {
      const what = { open: "not reached", hit: "reached", broken: "broken", missed: "not reached before the stop" }[s.state];
      return `${label(s)}: ${what}${s.when !== null && s.state !== "missed" ? ` on ${date(s.when)}` : ""}`;
    }),
  ];
  return {
    title: a.title,
    subtitle: [a.instrument.symbol, r.view.timeframe, `as of ${date(bars.time[start - 1]!)}`, a.author].filter(Boolean).join(" · "),
    start,
    end,
    from,
    events,
    summary,
  };
}

/** What to show for how long, at `speed` bars a second. A long story takes several bars a step. */
export function storySteps(s: Story, speed: number): StoryStep[] {
  const by = Math.max(1, Math.ceil((s.end - s.start) / 300));
  const stops = new Set(s.events.map((e) => e.shown));
  const steps: StoryStep[] = [{ shown: s.start, secs: 1.5, event: null, end: false }];
  for (let i = s.start + 1; i <= s.end; i++) {
    if ((i - s.start) % by !== 0 && !stops.has(i) && i !== s.end) continue;
    const now = s.events.filter((e) => e.shown === i);
    const event = now.length ? { shown: i, text: now.map((e) => e.text).join(" · "), good: now.every((e) => e.good) } : null;
    steps.push({ shown: i, secs: event ? 1.5 : 1 / speed, event, end: false });
  }
  steps.push({ shown: s.end, secs: 3.5, event: null, end: true });
  return steps;
}

type Ctx = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;
const FACE = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';

/** Captions over the chart, the same on screen and in exports. Sizes in CSS px. */
export function drawCaptions(ctx: Ctx, width: number, height: number, dark: boolean, s: Story, step: StoryStep, bars: BarData) {
  const ink = dark ? "#e6e8ec" : "#1c1f26";
  const muted = dark ? "#a4abb8" : "#5d6470";
  const box = dark ? "rgba(19, 22, 29, 0.88)" : "rgba(255, 255, 255, 0.92)";
  const text = (t: string, x: number, y: number, font: string, color: string, align: CanvasTextAlign = "left") => {
    ctx.font = `${font} ${FACE}`;
    ctx.fillStyle = color;
    ctx.textAlign = align;
    ctx.textBaseline = "middle";
    ctx.fillText(t, x, y);
  };
  const panel = (x: number, y: number, w: number, h: number) => {
    ctx.fillStyle = box;
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, 6);
    ctx.fill();
  };
  const measure = (t: string, font: string) => {
    ctx.font = `${font} ${FACE}`;
    return ctx.measureText(t).width;
  };

  const i = step.shown - 1;
  const move = bars.close[i]! / s.from - 1;
  const when = barDate(bars.time[i]!, bars.utcOffsetSecs, isIntraday(bars.time));
  const count = step.shown === s.start ? "" : ` · bar ${step.shown - s.start} of ${s.end - s.start}`;
  const second = `${when}${count}   ${price(bars.close[i]!)}  `;
  const w = Math.min(width - 24, Math.max(measure(s.title, "600 15px"), measure(s.subtitle, "12px"), measure(second, "13px") + 60) + 24);
  // Under the chart's own legend.
  panel(12, 46, w, 72);
  ctx.save();
  ctx.beginPath();
  ctx.rect(12, 46, w - 8, 72);
  ctx.clip();
  text(s.title, 24, 62, "600 15px", ink);
  text(s.subtitle, 24, 82, "12px", muted);
  text(second, 24, 102, "13px", ink);
  if (count) text(percent(move), 24 + measure(second, "13px"), 102, "600 13px", move >= 0 ? "#26a69a" : "#ef5350");
  ctx.restore();

  if (step.event) {
    const ew = measure(step.event.text, "600 16px") + 32;
    ctx.fillStyle = step.event.good ? "#26a69a" : "#ef5350";
    ctx.beginPath();
    ctx.roundRect((width - ew) / 2, height * 0.24, ew, 36, 6);
    ctx.fill();
    text(step.event.text, width / 2, height * 0.24 + 18, "600 16px", "#ffffff", "center");
  }
  if (step.end) {
    const lines = s.summary.slice(0, 8);
    const sw = Math.min(width - 24, Math.max(...lines.map((l) => measure(l, "14px"))) + 40);
    const sh = lines.length * 24 + 44;
    const [x, y] = [(width - sw) / 2, (height - sh) / 2];
    panel(x, y, sw, sh);
    text("What happened", x + 20, y + 22, "600 15px", ink);
    lines.forEach((l, k) => text(l, x + 20, y + 50 + k * 24, "14px", k < 2 ? ink : muted));
  }
}
