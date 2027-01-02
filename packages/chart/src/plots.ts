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

/** Structured metadata attached to interactive plot shapes and polygons. */
export interface PlotHitInfo {
  series?: string;
  index?: number;
  x?: string;
  y?: number;
  featureId?: string;
  featureName?: string;
}

/** Combined hit result returned by `plotHit`. */
export interface PlotHit {
  tip: string | null;
  info: PlotHitInfo | null;
}

export interface PlotSeriesMeta {
  name: string;
  color: string;
  axis: "left" | "right";
  hidden: boolean;
}

export interface PlotCrosshairPoint {
  x: number;
  px: number;
  py: number;
  xLabel: string;
  y: number;
}

export interface PlotCrosshairSeries {
  name: string;
  color: string;
  axis: "left" | "right";
  points: PlotCrosshairPoint[];
}

export interface PlotMeta {
  left: number;
  top: number;
  right: number;
  bottom: number;
  xKind: "num" | "time" | "log" | "band";
  xMin?: number;
  xMax?: number;
  cats?: string[];
  yMin?: number;
  yMax?: number;
  yLog: boolean;
  yRightMin?: number;
  yRightMax?: number;
  yRightLog: boolean;
  series: PlotSeriesMeta[];
  crosshair?: PlotCrosshairSeries[];
}

export type PlotMark =
  | { kind: "path"; rings: Array<Array<[number, number]>>; closed: boolean; fill?: string; stroke?: string; width: number; dash: boolean; tip?: string; hit?: PlotHitInfo }
  | { kind: "circle"; x: number; y: number; r: number; fill: string; tip?: string; hit?: PlotHitInfo }
  | { kind: "text"; x: number; y: number; text: string; size: number; align: "left" | "center" | "right"; color: string; bold: boolean };

export interface PlotScene {
  width: number;
  height: number;
  theme: { bg: string; text: string; muted: string; grid: string; up: string; down: string };
  marks: PlotMark[];
  /** What a reader should know, such as the box size chosen. */
  notes: string[];
  /** Cartesian plot geometry & crosshair series when applicable. */
  plot?: PlotMeta;
}

export interface PlotsApi {
  types(): PlotType[];
  /** Throws an Error that says what to change. */
  draw(spec: PlotSpec): PlotScene;
  svg(spec: PlotSpec): string;
  /** Cache a GeoJSON FeatureCollection or TopoJSON Topology for reuse via `geoRef`. */
  registerGeo(name: string, geo: unknown | string): void;
  unregisterGeo(name: string): boolean;
  listGeo(): string[];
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
      registerGeo: (name, geo) => m.registerGeo(name, typeof geo === "string" ? geo : JSON.stringify(geo)),
      unregisterGeo: (name) => m.unregisterGeo(name),
      listGeo: () => JSON.parse(m.listGeo()) as string[],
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

interface GpuPlot {
  bitmap: ImageBitmap;
  backend: string;
  msaa: number;
  oversample: number;
}

let gpuModPromise: Promise<{ renderPlotSceneGpu(json: string, scale: number): Promise<GpuPlot> } | null> | null = null;
let gpuQueue: Promise<unknown> = Promise.resolve();
let gpuFailed = false;

function loadGpuPlotModule() {
  if (gpuFailed) return Promise.resolve(null);
  gpuModPromise ??= import("./wasm/speedycharts_wasm.js")
    .then(async (m) => {
      await m.default();
      return {
        renderPlotSceneGpu: (json: string, scale: number) =>
          (m as unknown as { renderPlotSceneGpu(j: string, s: number): Promise<GpuPlot> }).renderPlotSceneGpu(json, scale),
      };
    })
    .catch(() => {
      gpuFailed = true;
      return null;
    });
  return gpuModPromise;
}

function paintText(ctx: CanvasRenderingContext2D, m: Extract<PlotMark, { kind: "text" }>) {
  ctx.font = `${m.bold ? 600 : 400} ${m.size}px system-ui, "Segoe UI", sans-serif`;
  ctx.textAlign = m.align;
  ctx.textBaseline = "middle";
  ctx.fillStyle = m.color;
  ctx.fillText(m.text, m.x, m.y);
}

/** Shrink shapes painted `over` times too large onto the canvas, then write the text sharp. */
function finish(canvas: HTMLCanvasElement, scene: PlotScene, scale: number, shapes: CanvasImageSource, over: number) {
  canvas.width = Math.round(scene.width * scale);
  canvas.height = Math.round(scene.height * scale);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  // Halving with "low" averages exactly four pixels, so shrink by halves.
  for (; over > 2; over /= 2) {
    const half = document.createElement("canvas");
    half.width = (canvas.width * over) / 2;
    half.height = (canvas.height * over) / 2;
    const h = half.getContext("2d");
    if (!h) break;
    h.imageSmoothingQuality = "low";
    h.drawImage(shapes, 0, 0, half.width, half.height);
    shapes = half;
  }
  ctx.imageSmoothingEnabled = over > 1;
  ctx.imageSmoothingQuality = "low";
  ctx.drawImage(shapes, 0, 0, canvas.width, canvas.height);
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  for (const m of scene.marks) if (m.kind === "text") paintText(ctx, m);
}

/**
 * Paint a `PlotScene` on the GPU (WebGPU or WebGL2), with Canvas 2D if there is none.
 * Shapes are painted larger than shown and shrunk, so lines stay smooth on ordinary
 * screens too; text is written at the exact size. `scale` is canvas pixels per scene unit.
 */
export async function paintPlotGpu(
  canvas: HTMLCanvasElement,
  scene: PlotScene,
  scale = globalThis.devicePixelRatio || 1,
): Promise<{ gpu: boolean; backend: string; msaa: number }> {
  const shapes = { ...scene, marks: scene.marks.filter((m) => m.kind !== "text") };
  const run = async () => {
    const mod = await loadGpuPlotModule();
    try {
      if (mod) {
        // What the pointer shows is of no use to the painter.
        const json = JSON.stringify(shapes, (k, v: unknown) => (k === "tip" || k === "hit" || k === "plot" ? undefined : v));
        const { bitmap, backend, msaa, oversample } = await mod.renderPlotSceneGpu(json, scale);
        finish(canvas, scene, scale, bitmap, oversample);
        bitmap.close();
        (globalThis as unknown as { __SPEEDY_GPU_PLOT__?: { backend: string; msaa: number } }).__SPEEDY_GPU_PLOT__ = { backend, msaa };
        return { gpu: true, backend, msaa };
      }
    } catch (e) {
      console.warn("SpeedyCharts: painting this plot without the GPU:", e);
    }
    const large = document.createElement("canvas");
    paintPlot(large, shapes, scale * 2);
    finish(canvas, scene, scale, large, 2);
    return { gpu: false, backend: "Canvas2D", msaa: 1 };
  };
  const job = gpuQueue.then(run, run);
  gpuQueue = job.catch(() => {});
  return job;
}

/** Paint a scene over the whole canvas; `scale` is canvas pixels per scene unit (min 2x for crisp lines/text). */
export function paintPlot(canvas: HTMLCanvasElement, scene: PlotScene, scale = Math.max(2, globalThis.devicePixelRatio || 1)): void {
  canvas.width = Math.round(scene.width * scale);
  canvas.height = Math.round(scene.height * scale);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  ctx.fillStyle = scene.theme.bg;
  ctx.fillRect(0, 0, scene.width, scene.height);
  ctx.lineJoin = "round";
  ctx.lineCap = "round";
  for (const m of scene.marks) {
    if (m.kind === "text") {
      paintText(ctx, m);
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

/** Structured hit info and tooltip for the topmost shape at a point, in scene units. */
export function plotHit(scene: PlotScene, x: number, y: number): PlotHit | null {
  probe ??= document.createElement("canvas").getContext("2d");
  if (!probe) return null;
  for (let i = scene.marks.length - 1; i >= 0; i--) {
    const m = scene.marks[i]!;
    if (m.kind === "text" || (!m.tip && !m.hit)) continue;
    if (m.kind === "circle") {
      const reach = Math.max(m.r, 5);
      if ((x - m.x) ** 2 + (y - m.y) ** 2 <= reach * reach) {
        return { tip: m.tip ?? null, info: m.hit ?? null };
      }
      continue;
    }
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
    if (m.fill ? probe.isPointInPath(x, y, "evenodd") : probe.isPointInStroke(x, y)) {
      return { tip: m.tip ?? null, info: m.hit ?? null };
    }
  }
  return null;
}

/** The text for the topmost shape at a point, in scene units; thin lines have some reach. */
export function plotTip(scene: PlotScene, x: number, y: number): string | null {
  return plotHit(scene, x, y)?.tip ?? null;
}

export interface MountPlotOptions {
  zoom?: boolean;
  pan?: boolean;
  crosshair?: boolean;
  legendToggle?: boolean;
  onClick?: (hit: PlotHit) => void;
  onHover?: (hit: PlotHit | null) => void;
  onRange?: (xMin: number | null, xMax: number | null) => void;
  onError?: (error: Error) => void;
}

export interface MountedPlot {
  readonly scene: PlotScene | null;
  update(spec: PlotSpec): void;
  setRange(xMin: number | null, xMax: number | null): void;
  resetZoom(): void;
  destroy(): void;
}

function fmtReadout(v: number): string {
  const a = Math.abs(v);
  if (a >= 1000) return v.toLocaleString("en-US", { maximumFractionDigits: 1 });
  if (a >= 1) return v.toLocaleString("en-US", { maximumFractionDigits: 3 });
  if (a === 0) return "0";
  return v.toPrecision(3);
}

/**
 * Mount an interactive plot into `container` with ResizeObserver, optional wheel zoom,
 * drag pan, shared x-axis crosshair readout, click callbacks, and legend series toggling.
 */
export function mountPlot(container: HTMLElement, initialSpec: PlotSpec, opts: MountPlotOptions = {}): MountedPlot {
  const wrap = document.createElement("div");
  wrap.style.cssText = "position:relative;width:100%;height:100%;display:flex;flex-direction:column;overflow:hidden;";
  wrap.setAttribute("data-theme-raw", "");

  const legendEl = document.createElement("div");
  legendEl.style.cssText = "display:none;flex-wrap:wrap;gap:6px 12px;padding:4px 8px;font:12px system-ui,sans-serif;user-select:none;";

  const stage = document.createElement("div");
  stage.style.cssText = "position:relative;flex:1;min-height:0;width:100%;overflow:hidden;";

  const canvas = document.createElement("canvas");
  canvas.style.cssText = "position:absolute;inset:0;width:100%;height:100%;display:block;";
  const overlay = document.createElement("canvas");
  overlay.style.cssText = "position:absolute;inset:0;width:100%;height:100%;display:block;pointer-events:none;";

  const tipEl = document.createElement("div");
  tipEl.style.cssText = "position:absolute;pointer-events:none;display:none;z-index:5;padding:6px 9px;border-radius:6px;font:11.5px/1.35 system-ui,sans-serif;white-space:pre-line;box-shadow:0 6px 18px rgba(0,0,0,.35);";

  stage.append(canvas, overlay, tipEl);
  if (opts.legendToggle) wrap.append(legendEl);
  wrap.append(stage);
  container.appendChild(wrap);

  let spec: PlotSpec = { ...initialSpec };
  let hidden = new Set<string>(Array.isArray(initialSpec.hidden) ? (initialSpec.hidden as string[]) : []);
  let xMin: number | null = typeof initialSpec.xMin === "number" ? initialSpec.xMin : null;
  let xMax: number | null = typeof initialSpec.xMax === "number" ? initialSpec.xMax : null;
  let scene: PlotScene | null = null;
  let apiRef: PlotsApi | null = null;
  let dead = false;
  let raf = 0;
  let drag: { startX: number; min: number; max: number; moved: boolean } | null = null;

  const paintLegend = () => {
    if (!opts.legendToggle || !scene?.plot?.series.length) {
      legendEl.style.display = "none";
      return;
    }
    legendEl.style.display = "flex";
    legendEl.textContent = "";
    for (const s of scene.plot.series) {
      const btn = document.createElement("button");
      btn.type = "button";
      const off = hidden.has(s.name);
      btn.style.cssText = `display:inline-flex;align-items:center;gap:5px;border:0;background:transparent;padding:1px 4px;cursor:pointer;font:inherit;color:${scene.theme.text};opacity:${off ? 0.38 : 1};text-decoration:${off ? "line-through" : "none"};`;
      const sw = document.createElement("span");
      sw.style.cssText = `display:inline-block;width:10px;height:10px;border-radius:2px;background:${s.color};`;
      btn.append(sw, document.createTextNode(s.name + (s.axis === "right" ? " (R)" : "")));
      btn.onclick = () => {
        if (hidden.has(s.name)) hidden.delete(s.name);
        else hidden.add(s.name);
        schedule();
      };
      legendEl.appendChild(btn);
    }
  };

  const drawNow = () => {
    raf = 0;
    if (dead || !apiRef) return;
    const w = Math.max(160, Math.round(stage.clientWidth || container.clientWidth || 640));
    const h = Math.max(160, Math.round(stage.clientHeight || container.clientHeight || 360));
    const merged: PlotSpec = {
      ...spec,
      width: w,
      height: h,
      ...(hidden.size ? { hidden: [...hidden] } : { hidden: undefined }),
      ...(xMin !== null && xMax !== null ? { xMin, xMax } : { xMin: undefined, xMax: undefined }),
    };
    try {
      const nextScene = apiRef.draw(merged);
      scene = nextScene;
      const scale = globalThis.devicePixelRatio || 1;
      void paintPlotGpu(canvas, nextScene, scale);
      overlay.width = Math.round(nextScene.width * scale);
      overlay.height = Math.round(nextScene.height * scale);
      tipEl.style.background = nextScene.theme.bg;
      tipEl.style.color = nextScene.theme.text;
      tipEl.style.border = `1px solid ${nextScene.theme.grid}`;
      paintLegend();
    } catch (e) {
      opts.onError?.(e instanceof Error ? e : new Error(String(e)));
    }
  };

  const schedule = () => {
    if (!raf && !dead) raf = requestAnimationFrame(drawNow);
  };

  const clearOverlay = () => {
    const ctx = overlay.getContext("2d");
    if (ctx) ctx.clearRect(0, 0, overlay.width, overlay.height);
    tipEl.style.display = "none";
  };

  const placeTip = (text: string, mx: number, my: number) => {
    tipEl.textContent = text;
    tipEl.style.display = "block";
    const w = stage.clientWidth;
    const tw = tipEl.offsetWidth || 140;
    const left = mx + 14 + tw > w ? Math.max(6, mx - tw - 12) : mx + 14;
    tipEl.style.left = `${left}px`;
    tipEl.style.top = `${Math.max(6, my - 10)}px`;
  };

  const handleMove = (e: PointerEvent) => {
    if (!scene) return;
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;

    if (drag && opts.pan && scene.plot && scene.plot.xMin !== undefined && scene.plot.xMax !== undefined) {
      const dx = x - drag.startX;
      if (Math.abs(dx) > 3) drag.moved = true;
      const pw = Math.max(1, scene.plot.right - scene.plot.left);
      const span = drag.max - drag.min;
      const shift = -(dx / pw) * span;
      xMin = drag.min + shift;
      xMax = drag.max + shift;
      opts.onRange?.(xMin, xMax);
      schedule();
      return;
    }

    const p = scene.plot;
    if (opts.crosshair && p?.crosshair?.length && x >= p.left && x <= p.right && y >= p.top && y <= p.bottom) {
      const scale = globalThis.devicePixelRatio || 1;
      const ctx = overlay.getContext("2d");
      if (ctx) {
        ctx.setTransform(scale, 0, 0, scale, 0, 0);
        ctx.clearRect(0, 0, scene.width, scene.height);
        ctx.strokeStyle = scene.theme.muted;
        ctx.lineWidth = 1;
        ctx.setLineDash([4, 4]);
        ctx.beginPath();
        ctx.moveTo(x, p.top);
        ctx.lineTo(x, p.bottom);
        ctx.stroke();
        ctx.setLineDash([]);

        const lines: string[] = [];
        let heading = "";
        for (const s of p.crosshair) {
          if (!s.points.length) continue;
          let best = s.points[0]!;
          let bd = Math.abs(best.px - x);
          for (let i = 1; i < s.points.length; i++) {
            const pt = s.points[i]!;
            const d = Math.abs(pt.px - x);
            if (d < bd) {
              best = pt;
              bd = d;
            }
          }
          if (!heading) heading = best.xLabel;
          lines.push(`${s.name}: ${fmtReadout(best.y)}`);
          ctx.fillStyle = s.color;
          ctx.beginPath();
          ctx.arc(best.px, best.py, 4, 0, Math.PI * 2);
          ctx.fill();
        }
        if (lines.length) {
          placeTip(`${heading}\n${lines.join("\n")}`, x, y);
        }
      }
      const hit = plotHit(scene, x, y);
      opts.onHover?.(hit);
      return;
    }

    clearOverlay();
    const hit = plotHit(scene, x, y);
    if (hit?.tip) placeTip(hit.tip, x, y);
    opts.onHover?.(hit);
  };

  const handleDown = (e: PointerEvent) => {
    if (!scene?.plot || !opts.pan || e.button !== 0) return;
    const p = scene.plot;
    if (p.xKind === "band" || p.xMin === undefined || p.xMax === undefined) return;
    const r = canvas.getBoundingClientRect();
    drag = { startX: e.clientX - r.left, min: p.xMin, max: p.xMax, moved: false };
    canvas.setPointerCapture(e.pointerId);
    canvas.style.cursor = "grabbing";
  };

  const handleUp = (e: PointerEvent) => {
    const moved = drag?.moved ?? false;
    drag = null;
    canvas.style.cursor = opts.onClick ? "pointer" : "default";
    if (!moved && scene && opts.onClick) {
      const r = canvas.getBoundingClientRect();
      const hit = plotHit(scene, e.clientX - r.left, e.clientY - r.top);
      if (hit) opts.onClick(hit);
    }
  };

  const handleWheel = (e: WheelEvent) => {
    if (!opts.zoom || !scene?.plot) return;
    const p = scene.plot;
    if (p.xKind === "band" || p.xMin === undefined || p.xMax === undefined) return;
    e.preventDefault();
    const r = canvas.getBoundingClientRect();
    const x = e.clientX - r.left;
    const t = Math.max(0, Math.min(1, (x - p.left) / Math.max(1, p.right - p.left)));
    const factor = e.deltaY > 0 ? 1.2 : 1 / 1.2;
    const span = p.xMax - p.xMin;
    const next = Math.max(span * factor, 1e-9);
    const anchor = p.xMin + span * t;
    xMin = anchor - next * t;
    xMax = anchor + next * (1 - t);
    opts.onRange?.(xMin, xMax);
    schedule();
  };

  const handleDbl = () => {
    if (!opts.zoom && !opts.pan) return;
    xMin = null;
    xMax = null;
    opts.onRange?.(null, null);
    schedule();
  };

  canvas.addEventListener("pointermove", handleMove);
  canvas.addEventListener("pointerleave", () => {
    clearOverlay();
    opts.onHover?.(null);
  });
  canvas.addEventListener("pointerdown", handleDown);
  canvas.addEventListener("pointerup", handleUp);
  canvas.addEventListener("wheel", handleWheel, { passive: false });
  canvas.addEventListener("dblclick", handleDbl);

  const ro = new ResizeObserver(() => schedule());
  ro.observe(stage);

  loadPlots().then(
    (loaded) => {
      if (dead) return;
      apiRef = loaded;
      drawNow();
    },
    (err: unknown) => opts.onError?.(err instanceof Error ? err : new Error(String(err))),
  );

  return {
    get scene() {
      return scene;
    },
    update(next) {
      spec = { ...next };
      if (Array.isArray(next.hidden)) hidden = new Set(next.hidden as string[]);
      schedule();
    },
    setRange(min, max) {
      xMin = min;
      xMax = max;
      schedule();
    },
    resetZoom() {
      xMin = null;
      xMax = null;
      opts.onRange?.(null, null);
      schedule();
    },
    destroy() {
      dead = true;
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
      wrap.remove();
    },
  };
}
