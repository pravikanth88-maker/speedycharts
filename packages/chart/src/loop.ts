// The frame loop shared by both hosts. It reads the latest input, lets the engine
// decide whether to draw, draws the engine's labels on the text layer, and records
// timing. The engine does no GPU work when idle.
import { absNow, type InputSnapshot } from "./control-block";
import { hostFeed, startFeed, type FeedHandle, type FeedReport, type HostFeed } from "./feed";
import type {
  ChartLook,
  DataCommand,
  DrawingCatalog,
  DrawingCommand,
  DrawingState,
  Answer,
  BarColumns,
  Question,
  PlanOverlay,
  ChartMark,
  DescribedBar,
  FeedSpec,
  FlowData,
  FlowStats,
  FlowTape,
  HoverInfo,
  LiveUpdate,
  IndicatorDef,
  IndicatorSpec,
  PriceLine,
} from "./protocol";
import { StatsCollector, type FrameStats } from "./stats";
import type { ChartEngine } from "./wasm/speedycharts_wasm.js";

export interface InputSource {
  read(): InputSnapshot;
  /** Called before the loop stops reading once a frame; false: there is newer input. */
  sleep?(): boolean;
}

/** Frames without anything to draw after which a chart sleeps. */
const IDLE_FRAMES = 30;
/** A sleeping chart still looks this often: its data's age and lost devices show with time. */
const ASLEEP_MS = 1000;

export interface LoopHandle {
  /** Something may have changed: draw again from the next frame on. */
  wake(): void;
  ask(question: Question): Promise<Answer>;
  setContinuous(on: boolean): void;
  /** Stop drawing (nobody can see it), or go on. */
  setPaused(on: boolean): void;
  data(command: DataCommand): void;
  options(o: ChartLook): void;
  /** Start a streaming source (replacing any other), or stop it with null. */
  feed(spec: FeedSpec | null): void;
  /** Bars and state from the host's own live source; null ends it (the bars stay). */
  live(update: LiveUpdate | null): void;
  /** Events marked on the price pane. */
  marks(marks: ChartMark[]): void;
  /** Horizontal reference/target lines on the price pane. */
  priceLines(lines: PriceLine[]): void;
  /** An option plan to the right of the last bar. */
  plan(plan: PlanOverlay | null): void;
  /** Order flow from the host. */
  flow(data: FlowData): void;
  /** Report trades and the book for a panel. */
  tape(on: boolean): void;
  /** Finer bars for the profiles. */
  profileBars(bars: BarColumns): void;
  /** Apply a drawing command. Returns an error message, if any. */
  drawing(command: DrawingCommand): string | null;
  /** Linked charts: another chart's crosshair time (UTC seconds), or null. */
  link(time: number | null): void;
  /** Linked charts: show this time range (UTC seconds). */
  view(left: number, right: number): void;
  stop(): void;
}

type TextCanvas = HTMLCanvasElement | OffscreenCanvas;
type TextContext = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;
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

const FACE = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';
const fonts = new Map<number, string>();
/** Font from the engine's packed number: bold 1, italic 2, px × 4 (0 = 12 px). */
function fontOf(f: unknown): string {
  const n = typeof f === "number" ? f : f ? 1 : 0;
  let s = fonts.get(n);
  if (!s) {
    s = `${n & 2 ? "italic " : ""}${n & 1 ? "600 " : ""}${n >> 2 || 12}px ${FACE}`;
    fonts.set(n, s);
  }
  return s;
}

/** Draw the engine's labels: a flat array of [x, y, text, align, color, background, bold]. */
function drawLabels(ctx: TextContext, canvas: TextCanvas, flat: unknown[], dpr: number) {
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.textBaseline = "middle";
  // End of the previous left-aligned label, for "after" labels (legend values).
  let end = 0;
  for (let i = 0; i + 6 < flat.length; i += 7) {
    let x = flat[i] as number;
    const y = flat[i + 1] as number;
    const text = flat[i + 2] as string;
    let align = flat[i + 3] as CanvasTextAlign | "after";
    const color = flat[i + 4] as string;
    const bg = flat[i + 5] as string | null;
    ctx.font = fontOf(flat[i + 6]);
    if (align === "after") {
      x += end;
      align = "left";
    }
    ctx.textAlign = align;
    if (align === "left" && !bg) end = x + ctx.measureText(text).width;
    if (bg) {
      const w = ctx.measureText(text).width + 10;
      const left = align === "center" ? x - w / 2 : align === "right" ? x - w : x;
      ctx.fillStyle = bg;
      ctx.beginPath();
      const h = Math.max(18, (Number(flat[i + 6]) >> 2) * 1.5);
      ctx.roundRect(left, y - h / 2, w, h, 3);
      ctx.fill();
      ctx.fillStyle = color;
      ctx.fillText(text, align === "left" ? x + 5 : align === "right" ? x - 5 : x, y);
    } else {
      ctx.fillStyle = color;
      ctx.fillText(text, x, y);
    }
  }
}

/** What linked charts need from this one. */
export interface SyncEvents {
  /** The time under this chart's crosshair changed (null: the pointer left the plot). */
  onHover?: (time: number | null, info?: HoverInfo | null) => void;
  /** The user panned or zoomed: the times at the plot's edges. */
  onView?: (left: number, right: number) => void;
}

export function runLoop(
  engine: ChartEngine,
  input: InputSource,
  text: TextCanvas,
  host: FrameStats["host"],
  report: (s: FrameStats) => void,
  onCursor: (cursor: string) => void = () => {},
  onFeed: FeedReport = () => {},
  onDrawings: (s: DrawingState) => void = () => {},
  sync: SyncEvents = {},
  /** The canvas the engine draws on, for captures. */
  plot?: TextCanvas,
  onTape: (t: FlowTape) => void = () => {},
): LoopHandle {
  let tapeOn = false;
  const tapeTo = (t: FlowTape) => {
    if (tapeOn) onTape(t);
  };
  const captures: Array<(b: ImageBitmap | null) => void> = [];
  let drawingVersion = -1;
  let hover: number | null = null;
  let viewVersion = 0;
  let feed: FeedHandle | null = null;
  let hostLive: HostFeed | null = null; // `feed`, when the host sends the bars
  let ticksSeen = 0;
  let ticksAt = performance.now();
  let cursor = "";
  const { raf, cancel } = frameScheduler();
  const ctx = text.getContext("2d") as TextContext | null;
  if (ctx) {
    ctx.font = fontOf(1);
    engine.setDigitWidth(ctx.measureText("0000000000").width / 10);
  }
  const stats = new StatsCollector(host);
  let lastSeq = -1;
  let pendingEventTime: number | null = null;
  let running = true;
  let resting: ReturnType<typeof setInterval> | null = null;
  let id = 0;
  let dpr = 1;
  // Asleep: the timer that looks now and then, instead of a callback every frame.
  let idle = 0;
  let asleep: ReturnType<typeof setTimeout> | null = null;

  const tick = (now: number) => {
    if (!running) return;
    const snap = input.read();
    if (snap.seq !== lastSeq) {
      lastSeq = snap.seq;
      dpr = snap.dpr || 1;
      const w = Math.max(1, Math.round(snap.cssWidth * dpr));
      const h = Math.max(1, Math.round(snap.cssHeight * dpr));
      if (text.width !== w || text.height !== h) {
        text.width = w;
        text.height = h;
      }
      engine.setInput(
        snap.pointerX,
        snap.pointerY,
        snap.inside,
        snap.buttons,
        snap.cssWidth,
        snap.cssHeight,
        snap.dpr,
        snap.wheelTotal,
        snap.doubleClicks,
        snap.dragTotalX,
        snap.dragTotalY,
        snap.keyPan,
        snap.keyZoom,
        snap.keyHome,
        snap.keyEnd,
        snap.presses,
        snap.pressX,
        snap.pressY,
      );
      if (snap.eventTime > 0) pendingEventTime = snap.eventTime;
      idle = 0;
    }

    const t0 = performance.now();
    let rendered = false;
    try {
      feed?.flush(now);
      if (captures.length) engine.invalidate();
      rendered = engine.frame(now);
      if (rendered && ctx) drawLabels(ctx, text, engine.labels() as unknown[], dpr);
      if (rendered && captures.length && plot) {
        // In the same task as the frame: afterwards the plot's canvas may be blank.
        const both = new OffscreenCanvas(text.width, text.height);
        const c = both.getContext("2d")!;
        c.drawImage(plot, 0, 0, both.width, both.height);
        c.drawImage(text, 0, 0);
        const done = captures.splice(0);
        // A bitmap can be handed over only once.
        for (const f of done.slice(1)) f(null);
        done[0]!(both.transferToImageBitmap());
      }
      if (rendered) {
        const c = engine.cursor();
        if (c !== cursor) {
          cursor = c;
          onCursor(c);
        }
      }
    } catch (e) {
      // Device loss and surface errors surface here; keep the loop alive to report them.
      console.warn("SpeedyCharts frame failed:", e);
    }
    const cpu = performance.now() - t0;
    // Drawing state for the host's UI, only when it changed.
    const dv = engine.drawingVersion();
    if (dv !== drawingVersion) {
      drawingVersion = dv;
      onDrawings(JSON.parse(engine.drawingState()) as DrawingState);
    }
    if (rendered) {
      const h = engine.hoverTime();
      const ht = Number.isNaN(h) ? null : h;
      if (ht !== hover) {
        hover = ht;
        const raw = ht !== null ? engine.hoverInfo() : "";
        const info = raw ? (JSON.parse(raw) as HoverInfo) : null;
        sync.onHover?.(ht, info);
      }
      const vv = engine.viewVersion();
      if (vv !== viewVersion) {
        viewVersion = vv;
        const t = engine.viewTimes();
        if (t.length === 2) sync.onView?.(t[0]!, t[1]!);
      }
    }

    let latency: number | null = null;
    if (rendered && pendingEventTime !== null) {
      latency = absNow() - pendingEventTime;
      pendingEventTime = null;
    }
    stats.frame(now, rendered, cpu, latency);
    const s = stats.take(now, 500, engine.deviceLost() ?? null);
    if (s) {
      const ticks = engine.feedTicks();
      const t = performance.now();
      s.ticksPerSec = ticks >= ticksSeen ? ((ticks - ticksSeen) * 1000) / Math.max(1, t - ticksAt) : 0;
      ticksSeen = ticks;
      ticksAt = t;
      s.bars = engine.barCount();
      const last = engine.lastClose();
      if (Number.isFinite(last)) s.last = last;
      report(s);
    }
    idle = rendered ? 0 : idle + 1;
    // A source of trades hands them over before each frame, so its chart stays awake.
    const streaming = feed !== null && feed !== hostLive;
    if (idle >= IDLE_FRAMES && !streaming && (input.sleep?.() ?? true)) {
      asleep = setTimeout(() => {
        asleep = null;
        tick(performance.now());
      }, ASLEEP_MS);
    } else id = raf(tick);
  };
  id = raf(tick);

  const wake = () => {
    idle = 0;
    if (asleep === null || !running) return;
    clearTimeout(asleep);
    asleep = null;
    id = raf(tick);
  };

  return {
    wake,
    setContinuous: (on) => engine.setContinuous(on),
    setPaused: (on) => {
      if (!running || on === (resting !== null)) return;
      if (on) {
        if (asleep !== null) clearTimeout(asleep);
        asleep = null;
        cancel(id);
        // Trades still arrive: take them in now and then, so they don't pile up.
        resting = setInterval(() => feed?.flush(performance.now()), 1000);
      } else {
        clearInterval(resting!);
        resting = null;
        engine.invalidate();
        id = raf(tick);
      }
    },
    data: (command) => {
      feed?.stop();
      feed = hostLive = null;
      applyData(engine, command);
    },
    feed: (spec) => {
      feed?.stop();
      hostLive = null;
      feed = spec ? startFeed(engine, spec, onFeed, tapeTo) : null;
      ticksSeen = 0;
    },
    live: (update) => {
      if (!update) {
        if (!hostLive) return;
        hostLive.stop();
        feed = hostLive = null;
        return;
      }
      const kind = update.kind ?? "live";
      if (hostLive?.kind !== kind) {
        feed?.stop();
        feed = hostLive = hostFeed(engine, update.source, kind);
      }
      hostLive.update(update);
    },
    marks: (m) => applyMarks(engine, m),
    priceLines: (l) => applyPriceLines(engine, l),
    flow: (d) => applyFlow(engine, d),
    tape: (on) => (tapeOn = on),
    ask: async (q) => {
      if (q.op === "capture") return new Promise((resolve) => captures.push(resolve));
      if (q.op === "flowStats") return JSON.parse(engine.flowStats()) as FlowStats;
      if (q.op === "indexOf") return [...engine.indicesOf(Float64Array.from(q.times, (t) => t ?? NaN))];
      return [...engine.timesAt(Float64Array.from(q.indices))];
    },
    plan: (p) => engine.setPlan(p ? JSON.stringify(p) : undefined),
    profileBars: (b) => engine.setProfileBars(b.time, b.open, b.high, b.low, b.close, b.volume),
    options: (o) => applyLook(engine, o),
    drawing: (command) => {
      try {
        engine.drawingCommand(JSON.stringify(command));
        return null;
      } catch (e) {
        return String(e);
      }
    },
    link: (time) => engine.setLinkedTime(time ?? NaN),
    view: (left, right) => engine.setViewTimes(left, right),
    stop: () => {
      feed?.stop();
      feed = hostLive = null;
      running = false;
      if (resting !== null) clearInterval(resting);
      if (asleep !== null) clearTimeout(asleep);
      cancel(id);
    },
  };
}

/** Add, replace (spec) or remove (null) an indicator. Returns an error message, if any. */
export function applyIndicator(engine: ChartEngine, id: number, spec: IndicatorSpec | null): string | null {
  if (!spec) {
    engine.removeIndicator(id);
    return null;
  }
  try {
    const on = spec.on;
    engine.setIndicator(id, spec.kind, new Float64Array(spec.params ?? []), spec.colors ?? [], spec.overlay, on?.kind, on && new Float64Array(on.params ?? []), on?.output, spec.formula, spec.scale);
    return null;
  } catch (e) {
    return String(e);
  }
}

/** Another symbol's bars, or only its newer ones. */
export function applySymbol(engine: ChartEngine, name: string, b: BarColumns, tail: boolean) {
  engine.setSymbol(name, tail, b.time, b.open, b.high, b.low, b.close, b.volume);
}

export function toolCatalogOf(engine: ChartEngine): DrawingCatalog {
  return JSON.parse(engine.drawingCatalog()) as DrawingCatalog;
}

export function catalogOf(engine: ChartEngine): IndicatorDef[] {
  return JSON.parse(engine.indicatorCatalog()) as IndicatorDef[];
}

export function applyLook(engine: ChartEngine, o: ChartLook) {
  if (o.style) engine.setStyle(o.style);
  if (o.scale) engine.setScale(o.scale);
  if (o.volume) engine.setVolume(o.volume);
  // A theme brings its own bar colours, so the user's go on again after it.
  if (o.theme) engine.setTheme(o.theme);
  if (o.barColors) engine.setBarColors(o.barColors.up, o.barColors.down);
  if (o.lastBarForming !== undefined) engine.setLastBarForming(o.lastBarForming);
  if (o.profiles) engine.setProfiles(JSON.stringify(o.profiles));
  if (o.patterns) engine.setPatterns(JSON.stringify(o.patterns));
  if (o.flow) engine.setFlow(JSON.stringify(o.flow));
  if (o.dataHealth !== undefined) engine.setDataHealth(o.dataHealth);
}

export function describeBar(engine: ChartEngine, time: number | null, step: number): DescribedBar | null {
  const r = engine.describe(time ?? NaN, step);
  return r ? { time: r[0] as number, text: r[1] as string } : null;
}

export function applyMarks(engine: ChartEngine, marks: ChartMark[]) {
  if (marks.some((m) => (m.kind && m.kind !== "flag") || m.price !== undefined)) {
    engine.setMarksJson(JSON.stringify(marks));
    return;
  }
  engine.setMarks(new Float64Array(marks.map((m) => m.time)), marks.map((m) => m.text), marks.map((m) => m.color));
}

export function applyPriceLines(engine: ChartEngine, lines: PriceLine[]) {
  engine.setPriceLines(JSON.stringify(lines));
}

export function applyFlow(engine: ChartEngine, d: FlowData) {
  if (d.rule) engine.setFlowRule(d.rule);
  const t = d.trades;
  if (t) engine.pushFlow(t.time, t.price, t.size, t.buy, d.estimated ?? false);
  for (const s of d.snapshots ?? []) engine.pushSnapshot(s.time, s.last, s.volume, s.bid ?? NaN, s.ask ?? NaN);
  for (const b of d.books ?? []) engine.pushDepth(b.time, b.bidPrice, b.bidSize, b.askPrice, b.askSize);
  if (d.gaps) engine.setFlowGaps(Float64Array.from(d.gaps.flat()));
}

export function applyData(engine: ChartEngine, command: DataCommand) {
  if (command.type === "synthetic") {
    engine.setSyntheticBars(command.count, command.seed, command.intraday ?? false);
    return;
  }
  const d = command.data;
  engine.setBars(d.symbol, d.detail, d.utcOffsetSecs, d.time, d.open, d.high, d.low, d.close, d.volume);
}
