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
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo; catalog: IndicatorDef[] }
  | { type: "indicatorError"; id: number; message: string }
  | { type: "feedReport"; error?: string; info?: string }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats }
  | { type: "cursor"; cursor: string };
