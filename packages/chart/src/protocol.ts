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

export type ToWorker =
  | {
      type: "init";
      canvas: OffscreenCanvas;
      backend: Backend;
      /** Shared input block, or null when the page is not cross-origin isolated. */
      control: SharedArrayBuffer | null;
      initial: InputSnapshot;
    }
  /** Input fallback when SharedArrayBuffer is unavailable: latest state, coalesced per frame. */
  | { type: "input"; snapshot: InputSnapshot }
  | { type: "continuous"; on: boolean }
  | { type: "dispose" };

export type FromWorker =
  | { type: "ready"; info: RendererInfo }
  | { type: "error"; message: string }
  | { type: "stats"; stats: FrameStats };
