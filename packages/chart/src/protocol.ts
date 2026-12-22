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
export type ScaleName = "linear" | "log" | "percent";
export type VolumeMode = "overlay" | "pane" | "hidden";
export type ThemeName = "dark" | "light";

/** How the chart looks. Omitted fields keep their current value. */
export interface ChartLook {
  style?: ChartStyle;
  scale?: ScaleName;
  volume?: VolumeMode;
  theme?: ThemeName;
  /** The last bar is still forming (live data): its indicator values are drawn as provisional. */
  lastBarForming?: boolean;
  /** Mark gaps and suspect bars (outliers, broken bars, likely unadjusted splits). */
  dataHealth?: boolean;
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
  overlay: boolean;
  params: IndicatorParamDef[];
  outputs: IndicatorOutputDef[];
  /** Horizontal guide levels, e.g. [30, 70] for RSI. */
  levels: number[];
  /** Fixed value range of its pane, e.g. [0, 100]. */
  range: [number, number] | null;
}

/** An indicator on the chart. Omitted params and colours take the defaults. */
export interface IndicatorSpec {
  kind: string;
  params?: number[];
  /** One `#rrggbb` colour per output. */
  colors?: string[];
  /** Over the price (true) or in its own pane (false); default from the catalog. */
  overlay?: boolean;
}

/** Newer bars for a chart whose host has its own live source (`ChartHandle.updateLive`). */
export interface LiveUpdate {
  /** Shown on the badge, e.g. "Kite". */
  source: string;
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
  | { kind: "binance"; symbol: string; interval: string; historyBars?: number }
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

export type ToWorker =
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
  | { type: "data"; command: DataCommand }
  | { type: "look"; look: ChartLook }
  /** Add or replace indicator `id`; `spec` null removes it. */
  | { type: "indicator"; id: number; spec: IndicatorSpec | null }
  | { type: "feed"; spec: FeedSpec | null }
  /** Null: the live source is gone; the bars stay. */
  | { type: "live"; update: LiveUpdate | null }
  | { type: "drawing"; command: DrawingCommand }
  /** Linked charts: another chart's crosshair time (UTC seconds), or null. */
  | { type: "link"; time: number | null }
  /** Linked charts: show this time range (UTC seconds). */
  | { type: "view"; left: number; right: number }
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo; catalog: IndicatorDef[]; tools: DrawingCatalog }
  | { type: "indicatorError"; id: number; message: string }
  | { type: "feedReport"; error?: string; info?: string }
  | { type: "drawings"; state: DrawingState }
  | { type: "drawingError"; message: string }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats }
  | { type: "cursor"; cursor: string }
  | { type: "hover"; time: number | null }
  | { type: "view"; left: number; right: number };
