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
}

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
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats }
  | { type: "cursor"; cursor: string };
