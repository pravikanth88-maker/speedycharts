// Messages between the page (main thread) and the chart worker.
import type { InputSnapshot } from "./control-block";
import type { FrameStats } from "./stats";

export type Backend = "auto" | "webgpu" | "webgl2";

export interface RendererInfo {
  backend: string;
  adapter: string;
  driver: string;
  surfaceFormat: string;
}

/** OHLCV columns for one instrument. `time` is seconds since the Unix epoch (UTC). */
export interface BarData {
  symbol: string;
  /** Shown next to the symbol in the legend, e.g. "NSE · 1D · Kite". */
  detail: string;
  /** Seconds added to UTC for exchange-local dates (IST = 19800). */
  utcOffsetSecs: number;
  time: Float64Array;
  open: Float64Array;
  high: Float64Array;
  low: Float64Array;
  close: Float64Array;
  volume: Float64Array;
}

export type ChartStyle = "candles" | "hollow" | "ohlc" | "heikin-ashi" | "line" | "area" | "baseline";
/** `percent` and `indexed` (from 100) measure from the first bar in view. */
export type ScaleName = "linear" | "log" | "percent" | "indexed";
export type VolumeMode = "overlay" | "pane" | "hidden";
export type ThemeName = "dark" | "light";

/** How the chart looks. Omitted fields keep their current value. */
export interface ChartLook {
  /** Order-flow charts. */
  flow?: FlowConfig;
  style?: ChartStyle;
  scale?: ScaleName;
  volume?: VolumeMode;
  theme?: ThemeName;
  /** The last bar is still forming (live data): its indicator values are drawn as provisional. */
  lastBarForming?: boolean;
  /** Mark gaps and suspect bars (outliers, broken bars, likely unadjusted splits). */
  dataHealth?: boolean;
  /** Up and down colours (`#rrggbb`) over the theme's own; null: the theme's. */
  barColors?: { up: string; down: string } | null;
  /** Volume profiles and Market Profile. */
  profiles?: ProfileConfig;
  /** Candlestick patterns, named on the candles. */
  patterns?: PatternConfig;
}

/** Which price profiles are drawn (docs/ARCHITECTURE.md section 18). */
export interface ProfileConfig {
  /** At the right edge: the bars on screen, or the last `days` sessions. */
  edge: "off" | "visible" | "composite";
  days: number;
  /** Inside each session: volume, or Market Profile (TPO). */
  sessions: "off" | "volume" | "market";
  group: "auto" | "day" | "week" | "month";
  /** Share inside the value area, e.g. 0.7. */
  valueArea: number;
  periodMinutes: number;
  /** Market Profile periods in the initial balance. */
  initialPeriods: number;
  /** Extend POCs no later session has traded. */
  naked: boolean;
  /** POC and value area as they stood at each bar. */
  developing: boolean;
}

/** Order-flow charts. They need trades with their side: a Binance feed with `flow`, or `pushFlow`. */
export interface FlowConfig {
  /** Volume by price inside each bar: sells × buys, their difference, or the total. */
  footprint: "off" | "pair" | "delta" | "total";
  /** Row height in price units; 0: as fine as can be read. */
  row: number;
  /** Diagonal ratio that counts as an imbalance, and how many in a row are "stacked". */
  ratio: number;
  stack: number;
  /** Cumulative delta (buys minus sells) in its own pane, afresh each session or not. */
  cvd: "off" | "line" | "candles";
  cvdReset: boolean;
  /** Delta per bar, and the bid-ask spread, in panes. */
  delta: boolean;
  spread: boolean;
  /** Circle orders of at least this size; 0: off, -1: the largest 0.2%. */
  big: number;
  /** Resting size in the order book by price and time. */
  heatmap: boolean;
  /** What traded at each price in view, by side, at the left edge. */
  profile: "off" | "split" | "delta";
}

/** Trades as columns: UTC ms, price, size, and 1 where the buyer took the offer. */
export interface FlowTrades {
  time: Float64Array;
  price: Float64Array;
  size: Float64Array;
  buy: Float64Array;
}

export interface FlowBook {
  bidPrice: Float64Array;
  bidSize: Float64Array;
  askPrice: Float64Array;
  askSize: Float64Array;
}

/** Order flow from the host's own source or recordings. The bars stay as they are. */
export interface FlowData {
  /** Build the bars from these trades by a rule (see `FeedSpec`); set empty bars first. */
  rule?: string;
  trades?: FlowTrades;
  /** The sides in `trades` were estimated. */
  estimated?: boolean;
  /** A source without single trades: sides are estimated from the quotes. */
  snapshots?: Array<{ time: number; last: number; volume: number; bid: number | null; ask: number | null }>;
  books?: Array<FlowBook & { time: number }>;
  /** Everything not recorded: [from, to] in UTC ms. */
  gaps?: Array<[number, number]>;
}

/** What just traded and what rests in the book, for a panel beside the chart. */
export interface FlowTape {
  trades: FlowTrades;
  book: FlowBook | null;
}

/** Totals and order sizes of the trades a chart holds. */
export interface FlowStats {
  estimated: boolean;
  trades: number;
  buys: number;
  sells: number;
  /** [smallest size, orders bought, orders sold]; each step doubles. */
  sizes: Array<[number, number, number]>;
  fromMs: number;
  toMs: number;
}

/** An option plan on the price chart: P&L cells to the right of the last bar. */
export interface PlanOverlay {
  name: string;
  /** Column edges, UTC seconds, ascending. */
  times: number[];
  /** Row edges, prices, descending. */
  prices: number[];
  /** P&L per row and column. */
  pnl: number[][];
  breakevens: number[];
  /** Where the expected-move cone starts, and its annual volatility (0: none). */
  forward: number;
  sigma: number;
}

/** Bar columns without a name. */
export type BarColumns = Pick<BarData, "time" | "open" | "high" | "low" | "close" | "volume">;

/** A bar in words, for keyboard use and screen readers. */
export interface DescribedBar {
  time: number;
  text: string;
}

/** Visual shape of a chart mark on the price pane. */
export type ChartMarkKind = "flag" | "arrowUp" | "arrowDown" | "dot";

/** An event marked on the price pane: a futures roll, a price adjustment, a signal arrow, a target hit. */
export interface ChartMark {
  /** UTC seconds. */
  time: number;
  text: string;
  /** `#rrggbb`. */
  color: string;
  kind?: ChartMarkKind;
  /** Optional price anchor for arrow/dot marks. */
  price?: number;
}

/** A horizontal reference/target line on the price pane. */
export interface PriceLine {
  price: number;
  color?: string;
  title?: string;
  dashed?: boolean;
}

/** Structured OHLCV + indicator readout for the bar under the crosshair. */
export interface HoverInfo {
  time: number;
  index: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
  studies: Array<{ title: string; values: Array<number | null> }>;
}

export interface IndicatorParamDef {
  name: string;
  default: number;
  min: number;
  max: number;
  /** Whole numbers only (periods). */
  integer: boolean;
}

export interface IndicatorOutputDef {
  name: string;
  plot: "line" | "histogram";
  /** Default colour, `#rrggbb`. */
  color: string;
}

/** A built-in indicator, as listed by `ChartHandle.indicatorCatalog`. */
export interface IndicatorDef {
  id: string;
  name: string;
  /** Drawn over the price by default (else in its own pane). */
  /** The heading it is listed under. */
  group: string;
  /** What it computes, for those written as a formula ($1 is the first parameter). */
  formula: string;
  overlay: boolean;
  params: IndicatorParamDef[];
  outputs: IndicatorOutputDef[];
  /** Horizontal guide levels, e.g. [30, 70] for RSI. */
  levels: number[];
  /** Fixed value range of its pane, e.g. [0, 100]. */
  range: [number, number] | null;
}

/** Which candlestick patterns to name on the chart. */
export interface PatternConfig {
  on: boolean;
  which: "all" | "bullish" | "bearish";
  /** Also the shapes that every few candles have (long lines, spinning tops). */
  everyday: boolean;
}

/** An indicator on the chart. Omitted params and colours take the defaults. */
export interface IndicatorSpec {
  /** An id of the catalogue, or `formula`. */
  kind: string;
  /**
   * For `formula`: its text, e.g. `ema(9) - ema(21)`, or another symbol such as `"NIFTY 50"`,
   * whose bars you give with `ChartHandle.setSymbol`.
   */
  formula?: string;
  /**
   * Over the price: on the price's scale (default); `compare` starts it where the price
   * starts when the scale is percent or indexed; `own` fits it to the pane by itself.
   */
  scale?: "price" | "compare" | "own";
  params?: number[];
  /** One `#rrggbb` colour per output. */
  colors?: string[];
  /** Over the price (true) or in its own pane (false); default from the catalog. */
  overlay?: boolean;
  /**
   * Compute it from an output of another indicator instead of the price, e.g. an EMA of
   * `{ kind: "rsi", params: [14] }`. It is drawn with that indicator if it is on the chart.
   */
  on?: { kind: string; params?: number[]; /** Which output, from 0. */ output?: number };
}

/** Newer bars for a chart whose host has its own live source (`ChartHandle.updateLive`). */
export interface LiveUpdate {
  /** Shown on the badge, e.g. "Kite". */
  source: string;
  /** What the badge calls the data (default "live"). */
  kind?: "live" | "delayed" | "replay";
  connected: boolean;
  /** Age of the newest data in ms, by the source's own clock. */
  ageMs: number;
  /** Replaces every bar from its first time on; later bars are appended. */
  bars?: Pick<BarData, "time" | "open" | "high" | "low" | "close" | "volume">;
}

/**
 * A streaming source. The chart loads its history, then streams trades into bars of
 * `interval` ("1s", "1m", "5m", "1h", "1d", …) and shows the data state on the chart.
 */
export type FeedSpec =
  /** Binance public market data (no key): history over REST, trades over WebSocket. */
  | { kind: "binance"; symbol: string; interval: string; historyBars?: number;
      /** Also fetch what order-flow charts need: past trades and the order book. */
      flow?: boolean;
      /** Close bars by "trades:N", "volume:N", "range:N", "delta:N" or "imbalance:N" instead of time. */
      rule?: string }
  /** Synthetic trades at a fixed rate after a synthetic 1-second history (stress tests). */
  | { kind: "replay"; ticksPerSecond: number; historyBars?: number; startPrice?: number; seed?: number };

/** Tool ids; `ChartHandle.drawingCatalog` lists them with names and categories. */
export type DrawingKind =
  | "trendline"
  | "ray"
  | "info_line"
  | "extended_line"
  | "trend_angle"
  | "horizontal_line"
  | "horizontal_ray"
  | "vertical_line"
  | "cross_line"
  | "parallel_channel"
  | "fib_retracement"
  | "fib_extension"
  | "long_position"
  | "short_position"
  | "forecast"
  | "path"
  | "brush"
  | "highlighter"
  | "arrow"
  | "arrow_marker"
  | "arrow_up"
  | "arrow_down"
  | "rectangle"
  | "rotated_rectangle"
  | "circle"
  | "ellipse"
  | "triangle"
  | "polyline"
  | "arc"
  | "text"
  | "callout"
  | "note"
  | "comment"
  | "price_label"
  | "price_note"
  | "pin"
  | "signpost"
  | "flag"
  | "table"
  | "price_range"
  | "date_range"
  | "date_price_range"
  | "regression_trend"
  | "flat_channel"
  | "disjoint_channel"
  | "pitchfork"
  | "schiff_pitchfork"
  | "modified_schiff_pitchfork"
  | "inside_pitchfork"
  | "anchored_vwap"
  | "fixed_range_volume_profile"
  | "anchored_volume_profile"
  | "fib_channel"
  | "fib_time_zone"
  | "trend_fib_time"
  | "fib_speed_fan"
  | "fib_speed_arcs"
  | "fib_circles"
  | "fib_spiral"
  | "fib_wedge"
  | "pitchfan"
  | "gann_box"
  | "gann_square"
  | "gann_square_fixed"
  | "gann_fan"
  | "xabcd"
  | "cypher"
  | "abcd"
  | "triangle_pattern"
  | "three_drives"
  | "head_shoulders"
  | "elliott_impulse"
  | "elliott_correction"
  | "elliott_triangle"
  | "elliott_double_combo"
  | "elliott_triple_combo"
  | "cyclic_lines"
  | "time_cycles"
  | "sine_line"
  | "bars_pattern"
  | "ghost_feed"
  | "sector"
  | "supply_zone"
  | "demand_zone"
  | "idea_bookmark"
  | "long_call"
  | "short_put"
  | "long_put"
  | "short_call"
  | "straddle"
  | "strangle"
  | "iron_condor"
  | "vertical_spread";

/** A drawing point: UTC seconds and price. Never a bar index, so it holds on every timeframe. */
export interface DrawingAnchor {
  time: number;
  price: number;
}

export interface Drawing {
  id: number;
  kind: DrawingKind;
  points: DrawingAnchor[];
  /** `#rrggbb` */
  color: string;
  width: number;
  /** Older documents' dashed flag; `params.line` supersedes it. */
  dashed: boolean;
  text: string;
  layer: number;
  /** Per-tool settings; absent fields take their defaults. */
  params?: DrawingParams;
}

export type LineStyle = "solid" | "dashed" | "dotted";
export type LineCap = "none" | "arrow" | "dot";

export interface DrawingLevel {
  value: number;
  /** `#rrggbb`; the drawing's colour when absent. */
  color?: string;
  enabled: boolean;
}

/** Position sizing: quantity = account × risk% ÷ stop distance, in whole lots (or `qty` when set). */
export interface DrawingRisk {
  account: number;
  risk_pct: number;
  lot: number;
  qty: number;
}

export interface DrawingParams {
  line?: LineStyle;
  start_cap?: LineCap;
  end_cap?: LineCap;
  extend_left?: boolean;
  extend_right?: boolean;
  /** Fill `#rrggbb` (the drawing's colour when absent) and opacity 0..1. */
  fill?: string;
  fill_opacity?: number;
  /** Custom Fibonacci levels (the standard ones when empty). */
  levels?: DrawingLevel[];
  /** px (12 when 0). */
  text_size?: number;
  bold?: boolean;
  italic?: boolean;
  text_background?: string;
  text_align?: "left" | "center" | "right";
  closed?: boolean;
  collapsed?: boolean;
  risk?: DrawingRisk;
  /** Regression channel width in σ (2 when absent). */
  std_dev?: number;
  /** Anchored VWAP bands in σ. */
  bands?: number[];
  /** Volume profile rows (24 when 0) and value area share (0.7). */
  rows?: number;
  value_area?: number;
  /** Elliott degree 0 (Grand Supercycle) to 8 (Subminuette); 5 (Minor) when absent. */
  degree?: number;
  /** Gann square fixed: price per bar. */
  ratio?: number;
}

/** Capability bits of a tool (what its properties offer). */
export const TOOL_CAPS = {
  line: 1,
  fill: 2,
  text: 4,
  extend: 8,
  caps: 16,
  levels: 32,
  risk: 64,
  close: 128,
  collapse: 256,
  multiline: 512,
  ask: 1024,
  deviation: 2048,
  profile: 4096,
  degree: 8192,
} as const;

/** A drawing tool, as `ChartHandle.drawingCatalog` lists it. */
export interface DrawingToolDef {
  id: DrawingKind;
  name: string;
  category: string;
  /** "points": a fixed number of clicks; "open": click until double-click or Enter; "freehand": drag. */
  placement: "points" | "open" | "freehand";
  anchors: number;
  clicks: number;
  shortcut: string | null;
  caps: number;
  hint: string;
  /** In the default favourites bar. */
  favourite: boolean;
}

export interface DrawingCatalog {
  categories: Array<{ id: string; name: string }>;
  tools: DrawingToolDef[];
}

export interface DrawingLayer {
  id: number;
  name: string;
  visible: boolean;
  locked: boolean;
  color: string;
}

/** All drawings of one instrument. Save it as JSON; load it back with `{ op: "load" }`. */
export interface DrawingDocument {
  version: number;
  layers: DrawingLayer[];
  drawings: Drawing[];
}

export type MagnetMode = "off" | "weak" | "strong";

export interface DrawingState {
  /** The key given with the last load: save `doc` under it. */
  key: string | null;
  /** Bumped on every change worth saving. */
  revision: number;
  doc: DrawingDocument;
  selected: Drawing | null;
  tool: DrawingKind | "cursor";
  magnet: MagnetMode;
  keepTool: boolean;
  canUndo: boolean;
  canRedo: boolean;
  activeLayer: number;
  /** Bumped when the selected drawing's text should be edited (placed or double-clicked). */
  textRequest: number;
}

export type DrawingCommand =
  | { op: "tool"; tool: DrawingKind | "cursor"; keep?: boolean }
  | { op: "magnet"; mode: MagnetMode }
  /**
   * Replace all drawings (another instrument): a saved document's JSON, or null for none.
   * `key` says where you save them; `DrawingState.key` echoes it.
   */
  | { op: "load"; doc: string | null; key?: string }
  /** Add a drawing (JSON of one) as one undoable step, with a new id, on the active layer. */
  | { op: "paste"; drawing: string }
  | { op: "undo" }
  | { op: "redo" }
  | { op: "delete" }
  | { op: "cancel" }
  | { op: "finish" }
  | { op: "select"; id: number | null }
  | { op: "style"; color?: string; width?: number; dashed?: boolean; text?: string; layer?: number; params?: DrawingParams }
  /** Delete every drawing (undo brings them back). */
  | { op: "clear" }
  | { op: "lockAll"; locked: boolean }
  | { op: "hideAll"; hidden: boolean }
  | { op: "addLayer"; name: string; color: string }
  | { op: "updateLayer"; id: number; name?: string; visible?: boolean; locked?: boolean; color?: string }
  | { op: "removeLayer"; id: number }
  | { op: "activeLayer"; id: number };

export type DataCommand =
  | { type: "bars"; data: BarData }
  | { type: "synthetic"; count: number; seed: number; intraday?: boolean };

/** Questions to a chart; the answer's type depends on `op`. */
export type Question =
  /** The next frame as a picture. */
  | { op: "capture" }
  /** Bar positions of UTC times (null: the last bar). */
  | { op: "indexOf"; times: Array<number | null> }
  /** UTC times of bar positions. */
  | { op: "timeAt"; indices: number[] }
  | { op: "flowStats" };

export type Answer = ImageBitmap | number[] | FlowStats | null;

export type ToWorker =
  /** Input is waiting in shared memory, and the loop is asleep. */
  | { type: "wake" }
  | { type: "ask"; id: number; question: Question }
  | {
      type: "init";
      canvas: OffscreenCanvas;
      text: OffscreenCanvas;
      backend: Backend;
      /** Shared input block, or null when the page is not cross-origin isolated. */
      control: SharedArrayBuffer | null;
      initial: InputSnapshot;
    }
  /** Input fallback when SharedArrayBuffer is unavailable: latest state, coalesced per frame. */
  | { type: "input"; snapshot: InputSnapshot }
  | { type: "continuous"; on: boolean }
  /** Stop drawing (off screen); data still arrives. */
  | { type: "pause"; on: boolean }
  | { type: "data"; command: DataCommand }
  | { type: "look"; look: ChartLook }
  /** Add or replace indicator `id`; `spec` null removes it. */
  | { type: "indicator"; id: number; spec: IndicatorSpec | null }
  /** Another symbol's bars, or (`tail`) only its newer ones. */
  | { type: "symbol"; name: string; bars: BarColumns; tail: boolean }
  | { type: "feed"; spec: FeedSpec | null }
  /** Null: the live source is gone; the bars stay. */
  | { type: "live"; update: LiveUpdate | null }
  | { type: "marks"; marks: ChartMark[] }
  | { type: "priceLines"; lines: PriceLine[] }
  | { type: "profileBars"; bars: BarColumns }
  | { type: "plan"; plan: PlanOverlay | null }
  | { type: "flow"; data: FlowData }
  /** Send "tape" messages from now on, or stop. */
  | { type: "tape"; on: boolean }
  /** Ask for a bar in words; answered with "described" and the same `id`. */
  | { type: "describe"; id: number; time: number | null; step: number }
  | { type: "drawing"; command: DrawingCommand }
  /** Linked charts: another chart's crosshair time (UTC seconds), or null. */
  | { type: "link"; time: number | null }
  /** Linked charts: show this time range (UTC seconds). */
  | { type: "view"; left: number; right: number }
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo; catalog: IndicatorDef[]; tools: DrawingCatalog }
  | { type: "indicatorError"; id: number; message: string }
  | { type: "described"; id: number; bar: DescribedBar | null }
  | { type: "answer"; id: number; value: Answer; error?: string }
  | { type: "feedReport"; error?: string; info?: string }
  | { type: "drawings"; state: DrawingState }
  | { type: "drawingError"; message: string }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats }
  | { type: "cursor"; cursor: string }
  | { type: "hover"; time: number | null; info?: HoverInfo | null }
  | { type: "tape"; tape: FlowTape }
  | { type: "view"; left: number; right: number };
