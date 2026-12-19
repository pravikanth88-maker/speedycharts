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

/**
 * A streaming source. The chart loads its history, then streams trades into bars of
 * `interval` ("1s", "1m", "5m", "1h", "1d", …) and shows the data state on the chart.
 */
export type FeedSpec =
  /** Binance public market data (no key): history over REST, trades over WebSocket. */
  | { kind: "binance"; symbol: string; interval: string; historyBars?: number }
  /** Synthetic trades at a fixed rate after a synthetic 1-second history (stress tests). */
  | { kind: "replay"; ticksPerSecond: number; historyBars?: number; startPrice?: number; seed?: number };

export type DrawingKind =
  | "trendline"
  | "ray"
  | "extended_line"
  | "horizontal_line"
  | "vertical_line"
  | "rectangle"
  | "parallel_channel"
  | "fib_retracement"
  | "fib_extension"
  | "text"
  | "callout"
  | "arrow_up"
  | "arrow_down"
  | "path"
  | "price_range"
  | "date_range";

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
  dashed: boolean;
  text: string;
  layer: number;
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
  | { op: "undo" }
  | { op: "redo" }
  | { op: "delete" }
  | { op: "cancel" }
  | { op: "finish" }
  | { op: "select"; id: number | null }
  | { op: "style"; color?: string; width?: number; dashed?: boolean; text?: string; layer?: number }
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
  | { type: "drawing"; command: DrawingCommand }
  /** Linked charts: another chart's crosshair time (UTC seconds), or null. */
  | { type: "link"; time: number | null }
  /** Linked charts: show this time range (UTC seconds). */
  | { type: "view"; left: number; right: number }
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo; catalog: IndicatorDef[] }
  | { type: "indicatorError"; id: number; message: string }
  | { type: "feedReport"; error?: string; info?: string }
  | { type: "drawings"; state: DrawingState }
  | { type: "drawingError"; message: string }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats }
  | { type: "cursor"; cursor: string }
  | { type: "hover"; time: number | null }
  | { type: "view"; left: number; right: number };
