// The chart types beyond price over time: bars, shares, distributions, hierarchies, flows,
// maps, 3D and charts derived from prices. `speedycharts-plot` (Rust, through its own small
// WASM module, loaded on first use) turns a JSON description into shapes; this file paints
// them on a canvas and finds what is under the pointer.

import type * as Wasm from "./wasm/speedycharts_plot_wasm.js";

type Cell = string | number | boolean | null;

/** Rows, columns, or names with rows of cells. */
export type PlotData = Array<Record<string, Cell>> | Record<string, Cell[]> | { columns: string[]; rows: Cell[][] };

/** A chart: its type, data, which columns to use, and any option the type takes. */
export interface PlotSpec {
  /** An id from `types()`, or a common name such as "doughnut". */
  type: string;
  data: PlotData;
  title?: string;
  subtitle?: string;
  x?: string;
  y?: string | string[];
  series?: string;
  value?: string | number;
  label?: string;
  theme?: "dark" | "light";
  width?: number;
  height?: number;
  [option: string]: unknown;
}

export interface PlotType {
  id: string;
  name: string;
  group: string;
  about: string;
  /** The columns and options it reads. */
  needs: string;
  /** Made from price bars: time, open, high, low, close, volume and symbol. */
  fromBars: boolean;
  example: PlotSpec;
}

export type PlotMark =
  | { kind: "path"; rings: Array<Array<[number, number]>>; closed: boolean; fill?: string; stroke?: string; width: number; dash: boolean; tip?: string }
  | { kind: "circle"; x: number; y: number; r: number; fill: string; tip?: string }
  | { kind: "text"; x: number; y: number; text: string; size: number; align: "left" | "center" | "right"; color: string; bold: boolean };

export interface PlotScene {
  width: number;
  height: number;
  theme: { bg: string; text: string; muted: string; grid: string; up: string; down: string };
  marks: PlotMark[];
  /** What a reader should know, such as the box size chosen. */
  notes: string[];
}

export interface PlotsApi {
  types(): PlotType[];
  /** Throws an Error that says what to change. */
  draw(spec: PlotSpec): PlotScene;
  svg(spec: PlotSpec): string;
}

let api: Promise<PlotsApi> | null = null;

/** The chart types, once their WASM module has loaded. */
export function loadPlots(): Promise<PlotsApi> {
  api ??= import("./wasm/speedycharts_plot_wasm.js").then(async (m: typeof Wasm) => {
    await m.default();
    let types: PlotType[] | null = null;
    return {
      types: () => (types ??= JSON.parse(m.plotTypes()) as PlotType[]),
      draw: (spec) => {
        const out = JSON.parse(m.plotDraw(JSON.stringify(spec))) as PlotScene | { error: string };
        if ("error" in out) throw new Error(out.error);
        return out;
      },
      svg: (spec) => m.plotSvg(JSON.stringify(spec)),
    };
  });
  return api;
}

function trace(ctx: CanvasRenderingContext2D, m: Extract<PlotMark, { kind: "path" }>) {
  ctx.beginPath();
  for (const r of m.rings) {
    r.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    if (m.closed) ctx.closePath();
  }
}

/** Paint a scene over the whole canvas; `scale` is canvas pixels per scene unit. */
export function paintPlot(canvas: HTMLCanvasElement, scene: PlotScene, scale = globalThis.devicePixelRatio || 1): void {
  canvas.width = Math.round(scene.width * scale);
  canvas.height = Math.round(scene.height * scale);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  ctx.fillStyle = scene.theme.bg;
  ctx.fillRect(0, 0, scene.width, scene.height);
  ctx.lineJoin = "round";
  ctx.textBaseline = "middle";
  for (const m of scene.marks) {
    if (m.kind === "text") {
      ctx.font = `${m.bold ? 600 : 400} ${m.size}px system-ui, "Segoe UI", sans-serif`;
      ctx.textAlign = m.align;
      ctx.fillStyle = m.color;
      ctx.fillText(m.text, m.x, m.y);
    } else if (m.kind === "circle") {
      ctx.beginPath();
      ctx.arc(m.x, m.y, m.r, 0, Math.PI * 2);
      ctx.fillStyle = m.fill;
      ctx.fill();
    } else {
      trace(ctx, m);
      if (m.fill) {
        ctx.fillStyle = m.fill;
        ctx.fill("evenodd");
      }
      if (m.stroke) {
        ctx.setLineDash(m.dash ? [4, 4] : []);
        ctx.strokeStyle = m.stroke;
        ctx.lineWidth = m.width;
        ctx.stroke();
      }
    }
  }
}

let probe: CanvasRenderingContext2D | null = null;

/** The text for the topmost shape at a point, in scene units; thin lines have some reach. */
export function plotTip(scene: PlotScene, x: number, y: number): string | null {
  probe ??= document.createElement("canvas").getContext("2d");
  if (!probe) return null;
  for (let i = scene.marks.length - 1; i >= 0; i--) {
    const m = scene.marks[i]!;
    if (m.kind === "text" || !m.tip) continue;
    if (m.kind === "circle") {
      const reach = Math.max(m.r, 5);
      if ((x - m.x) ** 2 + (y - m.y) ** 2 <= reach * reach) return m.tip;
      continue;
    }
    // Only shapes whose box holds the point are worth tracing.
    let [l, t, r, b] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const [px, py] of m.rings.flat()) {
      l = Math.min(l, px);
      r = Math.max(r, px);
      t = Math.min(t, py);
      b = Math.max(b, py);
    }
    if (x < l - 5 || x > r + 5 || y < t - 5 || y > b + 5) continue;
    trace(probe, m);
    probe.lineWidth = Math.max(m.width, 8);
    if (m.fill ? probe.isPointInPath(x, y, "evenodd") : probe.isPointInStroke(x, y)) return m.tip;
  }
  return null;
}
