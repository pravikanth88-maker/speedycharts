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
import { applyData, applyIndicator, applySymbol, describeBar, applyLook, catalogOf, runLoop, toolCatalogOf, type LoopHandle } from "./loop";
import type {
  Answer,
  Question,
  Backend,
  BarData,
  ChartLook,
  ChartMark,
  ChartMarkKind,
  ChartStyle,
  HoverInfo,
  PriceLine,
  DataCommand,
  Drawing,
  DrawingAnchor,
  DrawingCatalog,
  DrawingCommand,
  DrawingDocument,
  DrawingKind,
  DrawingLayer,
  DrawingLevel,
  DrawingParams,
  DrawingRisk,
  DrawingState,
  DrawingToolDef,
  LineCap,
  LineStyle,
  BarColumns,
  PlanOverlay,
  ProfileConfig,
  DescribedBar,
  FeedSpec,
  FlowBook,
  FlowConfig,
  FlowData,
  FlowStats,
  FlowTape,
  FlowTrades,
  LiveUpdate,
  FromWorker,
  MagnetMode,
  IndicatorDef,
  IndicatorSpec,
  PatternConfig,
  RendererInfo,
  ScaleName,
  ThemeName,
  ToWorker,
  VolumeMode,
} from "./protocol";
import type { FrameStats } from "./stats";
import type { ChartEngine } from "./wasm/speedycharts_wasm.js";
export { TOOL_CAPS } from "./protocol";
export { loadOptions } from "./options";
export { loadFormulas } from "./formula";
export type { FormulaError, FormulaInfo, FormulasApi, SymbolBook } from "./formula";
export { createSurface3D } from "./surface3d";
export type { Surface3DHandle, Surface3DOptions, Surface3DStyle } from "./surface3d";
export { loadPlots, mountPlot, paintPlot, paintPlotGpu, plotHit, plotTip } from "./plots";
export type {
  MountPlotOptions,
  MountedPlot,
  PlotCrosshairPoint,
  PlotCrosshairSeries,
  PlotData,
  PlotHit,
  PlotHitInfo,
  PlotMark,
  PlotMeta,
  PlotsApi,
  PlotScene,
  PlotSeriesMeta,
  PlotSpec,
  PlotType,
} from "./plots";
export type { ChainAnalysis, ChainQuote, ChainRow, ChainSide, OptionGreeks, PlanAnalysis, PlanLeg, PlanRequest, StrikePick, TemplateRequest, OptionsAnalysis, OptionsApi, OptionsRequest, OptionStrategy } from "./options";

export type {
  Backend,
  BarData,
  ChartLook,
  ChartMark,
  ChartMarkKind,
  ChartStyle,
  HoverInfo,
  PriceLine,
  Drawing,
  DrawingAnchor,
  DrawingCatalog,
  DrawingCommand,
  DrawingDocument,
  DrawingKind,
  DrawingLayer,
  DrawingLevel,
  DrawingParams,
  DrawingRisk,
  DrawingState,
  DrawingToolDef,
  LineCap,
  LineStyle,
  BarColumns,
  PlanOverlay,
  ProfileConfig,
  DescribedBar,
  FeedSpec,
  FlowBook,
  FlowConfig,
  FlowData,
  FlowStats,
  FlowTape,
  FlowTrades,
  LiveUpdate,
  FrameStats,
  IndicatorDef,
  IndicatorSpec,
  PatternConfig,
  MagnetMode,
  RendererInfo,
  ScaleName,
  ThemeName,
  VolumeMode,
};
export type HostKind = "worker" | "main";

export interface ChartOptions {
  host?: HostKind;
  /** Charts with this set share one worker and one GPU device: for pages with many. */
  shareWorker?: boolean;
  backend?: Backend;
  /** Render every frame instead of only when something changes (for measuring frame pacing). */
  continuous?: boolean;
  /** Bar style and theme at start-up. */
  look?: ChartLook;
  onStats?: (s: FrameStats) => void;
  /** An indicator could not be shown (e.g. unknown kind). */
  onIndicatorError?: (id: number, message: string) => void;
  /** A streaming source failed (error) or changed state (info, e.g. reconnecting). */
  onFeedReport?: (r: { error?: string; info?: string }) => void;
  /** The drawings, selection or drawing tool changed. Save `state.doc` when `revision` changes. */
  onDrawings?: (state: DrawingState) => void;
  /** A drawing command was refused. */
  onDrawingError?: (message: string) => void;
  /** Linked charts: the time under this chart's crosshair (UTC seconds), or null. */
  onHover?: (time: number | null) => void;
  /** Structured OHLCV + indicator readout for the bar under the crosshair. */
  onHoverInfo?: (info: HoverInfo | null) => void;
  /** Linked charts: the user panned or zoomed; the times at the plot's edges. */
  onView?: (left: number, right: number) => void;
  /** Trades and the order book of a Binance feed with `flow`, a few times a second, after `setTape(true)`. */
  onTape?: (tape: FlowTape) => void;
  /** Fired when the GPU device or WebGL context is lost before recovery attempts start. */
  onDeviceLost?: (reason: string) => void;
  /** Fired after automatic recovery re-creates the GPU surface and restores chart state. */
  onDeviceRecovered?: (info: RendererInfo, attempt: number) => void;
}

export interface ChartHandle {
  readonly host: HostKind;
  /** Resolves when the GPU is initialised, with the backend actually in use. */
  readonly ready: Promise<RendererInfo>;
  /** Whether input travels through shared memory (true) or messages (false). */
  readonly sharedInput: boolean;
  /** Show these bars. The arrays are transferred to the chart and become unusable here. */
  setBars(data: BarData): void;
  /** Order flow from the host's own source; send it after the bars it belongs to. */
  pushFlow(data: FlowData): void;
  /** Start or stop `onTape`. */
  setTape(on: boolean): void;
  /** Totals and order sizes of the trades held. */
  flowStats(): Promise<FlowStats>;
  /** Show a reproducible synthetic series: daily bars, or 1-minute bars with `intraday`. */
  setSyntheticBars(count: number, seed?: number, intraday?: boolean): void;
  /**
   * Show a streaming source: its history, then live updates. Replaces the bars;
   * `setBars`, `setSyntheticBars` or `null` stop it.
   */
  setFeed(spec: FeedSpec | null): void;
  /**
   * Keep the bars from `setBars` current from your own live source: sends newer bars and
   * how old the data is, which the chart's badge shows. Null ends it; the bars stay.
   */
  updateLive(update: LiveUpdate | null): void;
  /**
   * The bar `step` bars from the one at `time` (null: the newest) in words: date, prices,
   * volume and indicator values.
   */
  describe(time: number | null, step?: number): Promise<DescribedBar | null>;
  /** Mark events on the price pane, replacing earlier marks. */
  setMarks(marks: ChartMark[]): void;
  /** Horizontal reference/target lines on the price pane, replacing earlier ones. */
  setPriceLines(lines: PriceLine[]): void;
  /** The next frame as a picture, at the canvas's own resolution. Close it when done. */
  capture(): Promise<ImageBitmap>;
  /** Bar positions of UTC times: fractional between bars, running on past the last one, which null stands for. */
  indexOf(times: Array<number | null>): Promise<number[]>;
  /** UTC times of bar positions. */
  timeAt(indices: number[]): Promise<number[]>;
  /** Draw an option plan to the right of the last bar; null removes it. */
  setPlan(plan: PlanOverlay | null): void;
  /**
   * Finer bars of the instrument on the chart (1-minute bars under a daily chart), for
   * more exact profiles. Call it after `setBars`, which clears them; the arrays move to
   * the worker.
   */
  setProfileBars(bars: BarColumns): void;
  /** Change chart style, price scale, volume placement and/or theme. */
  setLook(look: ChartLook): void;
  /** The built-in indicators; resolves with `ready`. */
  readonly indicatorCatalog: Promise<IndicatorDef[]>;
  /** The drawing tools and their categories; resolves with `ready`. */
  readonly drawingCatalog: Promise<DrawingCatalog>;
  /** Show an indicator under your own `id` (adds it, or replaces what `id` showed). */
  setIndicator(id: number, spec: IndicatorSpec): void;
  removeIndicator(id: number): void;
  /**
   * Another symbol's bars, for the `formula` indicators that name it; with `tail`, only its
   * newer bars, which replace what it had from `time[0]` on. The arrays move to the worker.
   */
  setSymbol(name: string, bars: BarColumns, tail?: boolean): void;
  /** Drawing tools: pick a tool, load or edit drawings, undo and redo. */
  drawing(command: DrawingCommand): void;
  /** Linked charts: show another chart's crosshair at `time` (UTC seconds); null hides it. */
  setLinkedTime(time: number | null): void;
  /** Linked charts: show the time range [left, right] (UTC seconds). */
  setViewTimes(left: number, right: number): void;
  /** Zoom the time axis by `steps` (>0 zooms in, <0 zooms out). */
  zoom(steps: number): void;
  /** Reset the view to fit / latest bar. */
  resetView(): void;
  setContinuous(on: boolean): void;
  /** Stop drawing while the chart can't be seen. */
  setPaused(on: boolean): void;
  destroy(): void;
}

/** True when the page may use SharedArrayBuffer (needs COOP/COEP headers). */
export function sharedMemoryAvailable(): boolean {
  return typeof SharedArrayBuffer !== "undefined" && globalThis.crossOriginIsolated === true;
}

function questions(ask: (q: Question) => Promise<Answer>): Pick<ChartHandle, "capture" | "indexOf" | "timeAt" | "flowStats"> {
  return {
    capture: async () => {
      const b = await ask({ op: "capture" });
      if (!(b instanceof ImageBitmap)) throw new Error("the chart could not be captured");
      return b;
    },
    flowStats: async () => (await ask({ op: "flowStats" })) as FlowStats,
    indexOf: async (times) => (await ask({ op: "indexOf", times })) as number[],
    timeAt: async (indices) => (await ask({ op: "timeAt", indices })) as number[],
  };
}

/** Tracks DOM input and canvas size, and publishes snapshots to the host. */
class InputTracker {
  private snap: InputSnapshot = emptySnapshot();
  /** x of the last pointer event while the primary button is down, for drag totals. */
  private dragFrom: { x: number; y: number } | null = null;
  private readonly ro: ResizeObserver;
  private readonly off: Array<() => void> = [];

  constructor(
    private readonly el: HTMLElement,
    private readonly publish: (s: InputSnapshot) => void,
    /** Drawing shortcuts typed on the chart (Escape, Delete, Enter, undo, redo). */
    private readonly command: (c: DrawingCommand) => void = () => {},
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
      el.focus({ preventScroll: true }); // so the arrow keys reach the chart
      if (e.button === 0) {
        this.dragFrom = { x: e.clientX, y: e.clientY };
        // Where the press started decides what a drag does (pan, price axis, separator),
        // even if press, move and release all land within one frame.
        const r = el.getBoundingClientRect();
        this.snap = { ...this.snap, presses: this.snap.presses + 1, pressX: e.clientX - r.left, pressY: e.clientY - r.top };
      }
      this.pointer(e, true);
    });
    on("pointerup", (e) => {
      this.pointer(e, true);
      if (e.button === 0) this.dragFrom = null;
    });
    on("pointercancel", (e) => {
      this.pointer(e, false);
      this.dragFrom = null;
    });
    on("keydown", (e) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      const shortcut: DrawingCommand | null =
        mod && key === "z" && !e.shiftKey
          ? { op: "undo" }
          : mod && (key === "y" || (key === "z" && e.shiftKey))
            ? { op: "redo" }
            : mod || e.altKey
              ? null
              : e.key === "Escape"
                ? { op: "cancel" }
                : e.key === "Delete" || e.key === "Backspace"
                  ? { op: "delete" }
                  : e.key === "Enter"
                    ? { op: "finish" }
                    : null;
      if (shortcut) {
        e.preventDefault();
        this.command(shortcut);
        return;
      }
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      const s = this.snap;
      let patch: Partial<InputSnapshot> | null = null;
      switch (e.key) {
        case "ArrowLeft":
          patch = { keyPan: s.keyPan - 1 };
          break;
        case "ArrowRight":
          patch = { keyPan: s.keyPan + 1 };
          break;
        case "ArrowUp":
        case "+":
        case "=":
          patch = { keyZoom: s.keyZoom + 1 };
          break;
        case "ArrowDown":
        case "-":
          patch = { keyZoom: s.keyZoom - 1 };
          break;
        case "Home":
          patch = { keyHome: s.keyHome + 1 };
          break;
        case "End":
          patch = { keyEnd: s.keyEnd + 1 };
          break;
      }
      if (!patch) return;
      e.preventDefault();
      this.set({ ...patch, eventTime: performance.timeOrigin + e.timeStamp });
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

  zoom(steps: number) {
    if (!steps) return;
    this.set({ keyZoom: this.snap.keyZoom + steps, eventTime: performance.timeOrigin + performance.now() });
  }

  resetView() {
    this.set({ doubleClicks: this.snap.doubleClicks + 1, eventTime: performance.timeOrigin + performance.now() });
  }

  private pointer(e: PointerEvent, inside: boolean) {
    const r = this.el.getBoundingClientRect();
    let { dragTotalX, dragTotalY } = this.snap;
    if (this.dragFrom !== null) {
      dragTotalX += e.clientX - this.dragFrom.x;
      dragTotalY += e.clientY - this.dragFrom.y;
      this.dragFrom = { x: e.clientX, y: e.clientY };
    }
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    this.set({
      dragTotalX,
      dragTotalY,
      pointerX: x,
      pointerY: y,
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

  const makeInner = (wrappedOpts: ChartOptions): { handle: ChartHandle; wrap: HTMLElement } => {
    const wrap = document.createElement("div");
    wrap.style.cssText = "position:relative;width:100%;height:100%;overflow:hidden;";
    const canvas = document.createElement("canvas");
    canvas.style.cssText = "position:absolute;inset:0;display:block;width:100%;height:100%;touch-action:none;cursor:crosshair;outline:none;";
    canvas.tabIndex = 0; // focusable, for keyboard pan and zoom
    canvas.setAttribute("aria-label", "Price chart. Drag or arrow keys to pan, wheel or up and down arrows to zoom, Home and End to jump.");
    const text = document.createElement("canvas");
    text.style.cssText = "position:absolute;inset:0;display:block;width:100%;height:100%;pointer-events:none;";
    wrap.append(canvas, text);
    container.appendChild(wrap);
    const handle = host === "worker" ? workerHost(wrap, canvas, text, backend, wrappedOpts) : mainThreadHost(wrap, canvas, text, backend, wrappedOpts);
    return { handle, wrap };
  };

  // State snapshot for automatic recovery after GPU device / WebGL context loss.
  const MAX_RECOVER = 3;
  const BACKOFF_MS = [250, 1000, 3000];
  let cachedBars: BarData | null = null;
  let cachedSynth: { count: number; seed: number; intraday: boolean } | null = null;
  let cachedLook: ChartLook | undefined = opts.look ? { ...opts.look } : undefined;
  let cachedMarks: ChartMark[] | null = null;
  let cachedPriceLines: PriceLine[] | null = null;
  const cachedIndicators = new Map<number, IndicatorSpec>();
  let cachedView: [number, number] | null = null;
  let cachedFeed: FeedSpec | null = null;
  let cachedDrawDoc: string | null = null;
  let cachedDrawKey: string | null = null;
  let recovering = false;
  let attempts = 0;
  let destroyed = false;
  let recoverTimer: ReturnType<typeof setTimeout> | null = null;

  const cloneBars = (d: BarData): BarData => ({
    symbol: d.symbol,
    detail: d.detail,
    utcOffsetSecs: d.utcOffsetSecs,
    time: d.time.slice(),
    open: d.open.slice(),
    high: d.high.slice(),
    low: d.low.slice(),
    close: d.close.slice(),
    volume: d.volume.slice(),
  });

  const wrappedOpts: ChartOptions = {
    ...opts,
    onDrawings: (st) => {
      try {
        cachedDrawDoc = JSON.stringify(st.doc);
        cachedDrawKey = st.key;
      } catch {
        // ignore serialization issues
      }
      opts.onDrawings?.(st);
    },
    onView: (l, r) => {
      cachedView = [l, r];
      opts.onView?.(l, r);
    },
    onStats: (s) => {
      opts.onStats?.(s);
      if (s.deviceLost && !recovering && !destroyed && attempts < MAX_RECOVER) {
        const reason = s.deviceLost;
        recovering = true;
        opts.onDeviceLost?.(reason);
        const delay = BACKOFF_MS[attempts] ?? 3000;
        const attempt = ++attempts;
        recoverTimer = setTimeout(() => {
          recoverTimer = null;
          if (destroyed) return;
          try {
            current.handle.destroy();
          } catch {
            // already dead
          }
          current = makeInner(wrappedOpts);
          const h = current.handle;
          if (cachedLook) h.setLook(cachedLook);
          if (cachedBars) h.setBars(cloneBars(cachedBars));
          else if (cachedSynth) h.setSyntheticBars(cachedSynth.count, cachedSynth.seed, cachedSynth.intraday);
          else if (cachedFeed) h.setFeed(cachedFeed);
          if (cachedMarks) h.setMarks(cachedMarks);
          if (cachedPriceLines) h.setPriceLines(cachedPriceLines);
          cachedIndicators.forEach((spec, id) => h.setIndicator(id, spec));
          if (cachedDrawDoc) h.drawing({ op: "load", doc: cachedDrawDoc, key: cachedDrawKey ?? undefined });
          if (cachedView) h.setViewTimes(cachedView[0], cachedView[1]);
          h.ready
            .then((info) => {
              recovering = false;
              opts.onDeviceRecovered?.(info, attempt);
            })
            .catch(() => {
              recovering = false;
            });
        }, delay);
      }
    },
  };

  let current = makeInner(wrappedOpts);

  return {
    get host() {
      return current.handle.host;
    },
    get ready() {
      return current.handle.ready;
    },
    get sharedInput() {
      return current.handle.sharedInput;
    },
    get indicatorCatalog() {
      return current.handle.indicatorCatalog;
    },
    get drawingCatalog() {
      return current.handle.drawingCatalog;
    },
    setBars: (d) => {
      // Skip cloning for huge series (>250k bars) to avoid doubling peak RAM.
      cachedBars = d.time.length <= 250_000 ? cloneBars(d) : null;
      cachedSynth = null;
      cachedFeed = null;
      current.handle.setBars(d);
    },
    pushFlow: (d) => current.handle.pushFlow(d),
    setTape: (on) => current.handle.setTape(on),
    flowStats: () => current.handle.flowStats(),
    setSyntheticBars: (count, seed, intraday) => {
      cachedBars = null;
      cachedFeed = null;
      cachedSynth = { count, seed: seed ?? 1, intraday: intraday ?? false };
      current.handle.setSyntheticBars(count, seed, intraday);
    },
    setFeed: (spec) => {
      cachedFeed = spec;
      if (spec) {
        cachedBars = null;
        cachedSynth = null;
      }
      current.handle.setFeed(spec);
    },
    updateLive: (u) => current.handle.updateLive(u),
    describe: (t, step) => current.handle.describe(t, step),
    setMarks: (m) => {
      cachedMarks = m.slice();
      current.handle.setMarks(m);
    },
    setPriceLines: (l) => {
      cachedPriceLines = l.slice();
      current.handle.setPriceLines(l);
    },
    capture: () => current.handle.capture(),
    indexOf: (t) => current.handle.indexOf(t),
    timeAt: (i) => current.handle.timeAt(i),
    setPlan: (p) => current.handle.setPlan(p),
    setProfileBars: (b) => current.handle.setProfileBars(b),
    setLook: (l) => {
      cachedLook = { ...(cachedLook ?? {}), ...l };
      current.handle.setLook(l);
    },
    setIndicator: (id, spec) => {
      cachedIndicators.set(id, spec);
      current.handle.setIndicator(id, spec);
    },
    removeIndicator: (id) => {
      cachedIndicators.delete(id);
      current.handle.removeIndicator(id);
    },
    setSymbol: (n, b, t) => current.handle.setSymbol(n, b, t),
    drawing: (c) => current.handle.drawing(c),
    setLinkedTime: (t) => current.handle.setLinkedTime(t),
    setViewTimes: (l, r) => {
      cachedView = [l, r];
      current.handle.setViewTimes(l, r);
    },
    zoom: (s) => current.handle.zoom(s),
    resetView: () => current.handle.resetView(),
    setContinuous: (on) => current.handle.setContinuous(on),
    setPaused: (on) => current.handle.setPaused(on),
    destroy: () => {
      destroyed = true;
      if (recoverTimer !== null) {
        clearTimeout(recoverTimer);
        recoverTimer = null;
      }
      current.handle.destroy();
    },
  };
}

function transferables(d: BarData): Transferable[] {
  return [d.time, d.open, d.high, d.low, d.close, d.volume].map((a) => a.buffer as ArrayBuffer);
}

/**
 * The chart's worker. Browsers refuse a worker script from another origin (a CDN), so
 * there a small script of this page's own imports it.
 */
function startWorker(): Worker {
  // Bundlers look for exactly this expression, so it is written out in both places.
  try {
    return new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "SpeedyCharts" });
  } catch (e) {
    let url = "";
    const Address = class {
      constructor(u: URL) {
        url = u.href;
      }
    };
    ((Worker) => new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: "SpeedyCharts" }))(Address as unknown as typeof Worker);
    if (new URL(url).origin === location.origin) throw e;
    const blob = URL.createObjectURL(new Blob([`import ${JSON.stringify(url)};`], { type: "text/javascript" }));
    return new Worker(blob, { type: "module", name: "SpeedyCharts" });
  }
}

let common: { worker: Worker; charts: number } | null = null;

/** What a chart needs of its worker, own or shared. */
interface Line {
  post(m: ToWorker, transfer: Transferable[]): void;
  onMessage(fn: (m: FromWorker) => void): void;
  onError(fn: (message: string) => void): void;
  end(): void;
}

function openLine(share: boolean): Line {
  if (!share) {
    const worker = startWorker();
    return {
      post: (m, transfer) => worker.postMessage(m, transfer),
      onMessage: (fn) => (worker.onmessage = (ev: MessageEvent<FromWorker>) => fn(ev.data)),
      onError: (fn) => (worker.onerror = (e) => fn(e.message || "worker failed to start")),
      // Give the worker a moment to stop its loop, then make sure it is gone.
      end: () => void setTimeout(() => worker.terminate(), 100),
    };
  }
  common ??= { worker: startWorker(), charts: 0 };
  const own = common;
  own.charts++;
  const { port1, port2 } = new MessageChannel();
  own.worker.postMessage({ type: "connect", port: port2 }, [port2]);
  return {
    post: (m, transfer) => port1.postMessage(m, transfer),
    onMessage: (fn) => (port1.onmessage = (ev: MessageEvent<FromWorker>) => fn(ev.data)),
    onError: (fn) =>
      own.worker.addEventListener("error", (e) => {
        if (common === own) common = null; // the next chart tries a new one
        fn(e.message || "worker failed to start");
      }),
    end: () => {
      if (--own.charts) return;
      if (common === own) common = null;
      setTimeout(() => own.worker.terminate(), 100);
    },
  };
}

function workerHost(
  wrap: HTMLElement,
  canvas: HTMLCanvasElement,
  text: HTMLCanvasElement,
  backend: Backend,
  opts: ChartOptions,
): ChartHandle {
  const line = openLine(opts.shareWorker ?? false);
  const send = (m: ToWorker, transfer: Transferable[] = []) => line.post(m, transfer);
  let asked = 0;
  const answers = new Map<number, (bar: DescribedBar | null) => void>();
  const asks = new Map<number, (value: Answer, error?: string) => void>();

  const shared = sharedMemoryAvailable();
  const control = shared ? new SharedArrayBuffer(CONTROL_BLOCK_BYTES) : null;
  const writer = control ? new ControlBlockWriter(control) : null;

  // Without shared memory, coalesce input to at most one message per main-thread frame.
  let pending: InputSnapshot | null = null;
  let flushScheduled = false;
  const publish = (s: InputSnapshot) => {
    if (writer) {
      if (writer.write(s)) send({ type: "wake" });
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

  const tracker = new InputTracker(canvas, publish, (command) => send({ type: "drawing", command }));
  const initial = tracker.current();
  writer?.write(initial);

  const offscreen = canvas.transferControlToOffscreen();
  const offText = text.transferControlToOffscreen();
  let resolveCatalog: (c: IndicatorDef[]) => void = () => {};
  const indicatorCatalog = new Promise<IndicatorDef[]>((r) => (resolveCatalog = r));
  let resolveTools: (c: DrawingCatalog) => void = () => {};
  const drawingCatalog = new Promise<DrawingCatalog>((r) => (resolveTools = r));
  const ready = new Promise<RendererInfo>((resolve, reject) => {
    line.onMessage((m) => {
      if (m.type === "ready") {
        resolveCatalog(m.catalog);
        resolveTools(m.tools);
        resolve(m.info);
      } else if (m.type === "indicatorError") opts.onIndicatorError?.(m.id, m.message);
      else if (m.type === "feedReport") opts.onFeedReport?.({ error: m.error, info: m.info });
      else if (m.type === "error") reject(new Error(m.message));
      else if (m.type === "stats") opts.onStats?.(m.stats);
      else if (m.type === "cursor") canvas.style.cursor = m.cursor;
      else if (m.type === "drawings") opts.onDrawings?.(m.state);
      else if (m.type === "drawingError") opts.onDrawingError?.(m.message);
      else if (m.type === "described") {
        answers.get(m.id)?.(m.bar);
        answers.delete(m.id);
      } else if (m.type === "answer") {
        asks.get(m.id)?.(m.value, m.error);
        asks.delete(m.id);
      } else if (m.type === "hover") {
        opts.onHover?.(m.time);
        opts.onHoverInfo?.(m.info ?? null);
      }
      else if (m.type === "tape") opts.onTape?.(m.tape);
      else if (m.type === "view") opts.onView?.(m.left, m.right);
    });
    line.onError((message) => reject(new Error(message)));
  });
  send({ type: "init", canvas: offscreen, text: offText, backend, control, initial }, [offscreen, offText]);
  if (opts.continuous) send({ type: "continuous", on: true });
  if (opts.look) send({ type: "look", look: opts.look });

  const data = (command: DataCommand) =>
    send({ type: "data", command }, command.type === "bars" ? transferables(command.data) : []);

  return {
    host: "worker",
    ready,
    sharedInput: shared,
    setBars: (d) => data({ type: "bars", data: d }),
    setSyntheticBars: (count, seed = 1, intraday = false) => data({ type: "synthetic", count, seed, intraday }),
    setFeed: (spec) => send({ type: "feed", spec }),
    updateLive: (update) => send({ type: "live", update }),
    describe: (time, step = 0) =>
      new Promise((resolve) => {
        const id = ++asked;
        answers.set(id, resolve);
        send({ type: "describe", id, time, step });
      }),
    setPlan: (plan) => send({ type: "plan", plan }),
    pushFlow: (d) => send({ type: "flow", data: d }),
    setTape: (on) => send({ type: "tape", on }),
    ...questions(
      (question) =>
        new Promise((resolve, reject) => {
          const id = ++asked;
          asks.set(id, (value, error) => (error ? reject(new Error(error)) : resolve(value)));
          send({ type: "ask", id, question });
        }),
    ),
    setMarks: (marks) => send({ type: "marks", marks }),
    setPriceLines: (lines) => send({ type: "priceLines", lines }),
    setProfileBars: ({ time, open, high, low, close, volume }) =>
      send({ type: "profileBars", bars: { time, open, high, low, close, volume } }, [time, open, high, low, close, volume].map((c) => c.buffer as ArrayBuffer)),
    setLook: (look) => send({ type: "look", look }),
    indicatorCatalog,
    drawingCatalog,
    setIndicator: (id, spec) => send({ type: "indicator", id, spec }),
    removeIndicator: (id) => send({ type: "indicator", id, spec: null }),
    setSymbol: (name, { time, open, high, low, close, volume }, tail = false) =>
      send({ type: "symbol", name, tail, bars: { time, open, high, low, close, volume } }, [time, open, high, low, close, volume].map((c) => c.buffer as ArrayBuffer)),
    drawing: (command) => send({ type: "drawing", command }),
    setLinkedTime: (time) => send({ type: "link", time }),
    setViewTimes: (left, right) => send({ type: "view", left, right }),
    zoom: (steps) => tracker.zoom(steps),
    resetView: () => tracker.resetView(),
    setContinuous: (on) => send({ type: "continuous", on }),
    setPaused: (on) => send({ type: "pause", on }),
    destroy: () => {
      send({ type: "dispose" });
      tracker.dispose();
      wrap.remove();
      line.end();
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
  let loop: LoopHandle | null = null;
  const pendingDrawing: DrawingCommand[] = [];
  const drawing = (command: DrawingCommand) => {
    if (!loop) {
      pendingDrawing.push(command);
      return;
    }
    const err = loop.drawing(command);
    loop.wake();
    if (err) opts.onDrawingError?.(err);
  };
  const tracker = new InputTracker(
    canvas,
    (s) => {
      latest = s;
      writer?.write(s);
      loop?.wake();
    },
    drawing,
  );
  latest = tracker.current();
  writer?.write(latest);

  let continuous = opts.continuous ?? false;
  let paused = false;
  let pendingData: DataCommand | null = null;
  let pendingFeed: FeedSpec | null = null;
  let pendingPlan: PlanOverlay | null = null;
  let pendingProfileBars: BarColumns | null = null;
  let pendingMarks: ChartMark[] | null = null;
  let pendingPriceLines: PriceLine[] | null = null;
  const pendingFlow: FlowData[] = [];
  let tapeOn = false;
  let look: ChartLook = opts.look ?? {};
  let destroyed = false;
  let engineRef: ChartEngine | null = null;
  const indicators = new Map<number, IndicatorSpec>();
  const pendingSymbols: Array<[string, BarColumns, boolean]> = [];
  let linked: number | null = null;
  let pendingView: [number, number] | null = null;
  const indicator = (id: number, spec: IndicatorSpec | null) => {
    if (!engineRef) return;
    const err = applyIndicator(engineRef, id, spec);
    if (err) opts.onIndicatorError?.(id, err);
  };
  let resolveCatalog: (c: IndicatorDef[]) => void = () => {};
  const indicatorCatalog = new Promise<IndicatorDef[]>((r) => (resolveCatalog = r));
  let resolveTools: (c: DrawingCatalog) => void = () => {};
  const drawingCatalog = new Promise<DrawingCatalog>((r) => (resolveTools = r));

  const ready = (async () => {
    const wasm = await import("./wasm/speedycharts_wasm.js");
    await wasm.default();
    const engine = await wasm.createEngineCanvas(canvas, backend);
    if (destroyed) {
      engine.free();
      throw new Error("chart destroyed during start-up");
    }
    applyLook(engine, look);
    engineRef = engine;
    if (pendingData) applyData(engine, pendingData);
    pendingData = null;
    for (const [name, bars, tail] of pendingSymbols.splice(0)) applySymbol(engine, name, bars, tail);
    for (const [id, spec] of indicators) indicator(id, spec);
    resolveCatalog(catalogOf(engine));
    resolveTools(toolCatalogOf(engine));
    loop = runLoop(
      engine,
      // Woken by the tracker, so it needs no sleep of its own.
      { read: () => reader?.read() ?? latest },
      text,
      "main",
      (s) => opts.onStats?.(s),
      (c) => (canvas.style.cursor = c),
      (r) => opts.onFeedReport?.(r),
      (st) => opts.onDrawings?.(st),
      {
        onHover: (t, info) => {
          opts.onHover?.(t);
          opts.onHoverInfo?.(info ?? null);
        },
        onView: (l, r) => opts.onView?.(l, r),
      },
      canvas,
      (t) => opts.onTape?.(t),
    );
    loop.tape(tapeOn);
    loop.setContinuous(continuous);
    loop.setPaused(paused);
    if (linked !== null) loop.link(linked);
    const pv = pendingView as [number, number] | null;
    if (pv) loop.view(pv[0], pv[1]);
    for (const c of pendingDrawing.splice(0)) drawing(c);
    if (pendingPlan) loop.plan(pendingPlan);
    pendingPlan = null;
    if (pendingProfileBars) loop.profileBars(pendingProfileBars);
    pendingProfileBars = null;
    for (const d of pendingFlow.splice(0)) loop.flow(d);
    if (pendingMarks) loop.marks(pendingMarks);
    pendingMarks = null;
    if (pendingPriceLines) loop.priceLines(pendingPriceLines);
    pendingPriceLines = null;
    if (pendingFeed) loop.feed(pendingFeed);
    pendingFeed = null;
    return engine.info() as RendererInfo;
  })();

  const data = (command: DataCommand) => {
    pendingFeed = null;
    if (loop) loop.data(command);
    else pendingData = command;
  };

  const handle: ChartHandle = {
    host: "main",
    ready,
    sharedInput: shared,
    setBars: (d) => data({ type: "bars", data: d }),
    setSyntheticBars: (count, seed = 1, intraday = false) => data({ type: "synthetic", count, seed, intraday }),
    setFeed: (spec) => {
      if (loop) loop.feed(spec);
      else {
        pendingFeed = spec;
        if (spec) pendingData = null;
      }
    },
    updateLive: (update) => loop?.live(update),
    describe: async (time, step = 0) => (engineRef ? describeBar(engineRef, time, step) : null),
    ...questions(async (q) => {
      await ready;
      return loop!.ask(q);
    }),
    pushFlow: (d) => {
      if (loop) loop.flow(d);
      else pendingFlow.push(d);
    },
    setTape: (on) => {
      tapeOn = on;
      loop?.tape(on);
    },
    setPlan: (plan) => {
      if (loop) loop.plan(plan);
      else pendingPlan = plan;
    },
    setProfileBars: (bars) => {
      if (loop) loop.profileBars(bars);
      else pendingProfileBars = bars;
    },
    setMarks: (marks) => {
      if (loop) loop.marks(marks);
      else pendingMarks = marks;
    },
    setPriceLines: (lines) => {
      if (loop) loop.priceLines(lines);
      else pendingPriceLines = lines;
    },
    setLook: (l) => {
      look = { ...look, ...l };
      loop?.options(l);
    },
    indicatorCatalog,
    drawingCatalog,
    setIndicator: (id, spec) => {
      indicators.set(id, spec);
      indicator(id, spec);
    },
    removeIndicator: (id) => {
      indicators.delete(id);
      indicator(id, null);
    },
    setSymbol: (name, bars, tail = false) => {
      if (engineRef) applySymbol(engineRef, name, bars, tail);
      else pendingSymbols.push([name, bars, tail]);
    },
    drawing,
    setLinkedTime: (time) => {
      linked = time;
      loop?.link(time);
    },
    setViewTimes: (left, right) => {
      if (loop) loop.view(left, right);
      else pendingView = [left, right];
    },
    zoom: (steps) => tracker.zoom(steps),
    resetView: () => tracker.resetView(),
    setContinuous: (on) => {
      continuous = on;
      loop?.setContinuous(on);
    },
    setPaused: (on) => {
      paused = on;
      loop?.setPaused(on);
    },
    destroy: () => {
      destroyed = true;
      loop?.stop();
      tracker.dispose();
      wrap.remove();
    },
  };
  // Whatever is called may show, so it wakes a sleeping loop.
  const waking = (f: (...args: unknown[]) => unknown) => (...args: unknown[]) => {
    const r = f(...args);
    loop?.wake();
    return r;
  };
  return Object.fromEntries(Object.entries(handle).map(([k, v]) => [k, typeof v === "function" ? waking(v as (...args: unknown[]) => unknown) : v])) as unknown as ChartHandle;
}

export { absNow };
