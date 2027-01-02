// Optional GPU-accelerated 3D heightfield/surface viewer (WebGPU with WebGL2 fallback).
// Uses its own lazily loaded WASM module (`speedycharts_surface3d_wasm`) so chart pages
// never pay the download cost unless they mount a 3D surface.

export interface Surface3DStyle {
  zScale?: number;
  baseY?: number;
  wireStep?: number;
  skirt?: boolean;
  glowStrength?: number;
  ambient?: number;
}

export interface Surface3DOptions {
  style?: Surface3DStyle;
  onCamera?: () => void;
  onError?: (err: Error) => void;
}

export interface Surface3DHandle {
  readonly backend: string;
  setGrid(cols: number, rows: number, heights: Float32Array, colorsRgb: Float32Array): void;
  setStyle(style: Surface3DStyle): void;
  setCamera(azimuth: number, elevation: number, distance: number, target?: [number, number, number]): void;
  resetCamera(): void;
  /** Project world coordinates `(x, y, z)` to CSS pixels `(px, py, ndcZ)` for 2D callout overlays. */
  project(x: number, y: number, z: number): [number, number, number];
  render(): void;
  destroy(): void;
}

interface WasmSurfaceHandle {
  backend(): string;
  resize(w: number, h: number): void;
  setGrid(cols: number, rows: number, heights: Float32Array, colorsRgb: Float32Array): void;
  setStyle(zScale: number, baseY: number, wireStep: number, skirt: boolean, glowStrength: number, ambient: number): void;
  orbit(dAz: number, dEl: number): void;
  zoom(factor: number): void;
  setCamera(az: number, el: number, dist: number, tx: number, ty: number, tz: number): void;
  project(x: number, y: number, z: number, width: number, height: number): Float32Array;
  render(): void;
  free(): void;
}

interface WasmSurfaceModule {
  default(): Promise<unknown>;
  createSurface3D(canvas: HTMLCanvasElement, width: number, height: number): Promise<WasmSurfaceHandle>;
}

let modulePromise: Promise<WasmSurfaceModule> | null = null;

function loadModule(): Promise<WasmSurfaceModule> {
  if (!modulePromise) {
    // A plain path, so that bundlers take the module along.
    modulePromise = (import("./wasm/speedycharts_surface3d_wasm.js") as unknown as Promise<WasmSurfaceModule>).then(async (m) => {
      await m.default();
      return m;
    });
  }
  return modulePromise;
}

/** Mount an interactive GPU 3D surface inside `container` with damped orbit controls. */
export async function createSurface3D(container: HTMLElement, opts: Surface3DOptions = {}): Promise<Surface3DHandle> {
  const mod = await loadModule();
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "position:absolute;inset:0;width:100%;height:100%;display:block;cursor:grab;touch-action:none;";
  container.appendChild(canvas);

  const dpr = Math.min(2, globalThis.devicePixelRatio || 1);
  const w0 = Math.max(1, Math.round((container.clientWidth || 640) * dpr));
  const h0 = Math.max(1, Math.round((container.clientHeight || 400) * dpr));
  canvas.width = w0;
  canvas.height = h0;

  const wasm = await mod.createSurface3D(canvas, w0, h0).catch((e: unknown) => {
    canvas.remove();
    throw e;
  });
  const style: Required<Surface3DStyle> = {
    zScale: opts.style?.zScale ?? 0.24,
    baseY: opts.style?.baseY ?? -0.16,
    wireStep: opts.style?.wireStep ?? 4,
    skirt: opts.style?.skirt ?? true,
    glowStrength: opts.style?.glowStrength ?? 0.45,
    ambient: opts.style?.ambient ?? 0.36,
  };
  wasm.setStyle(style.zScale, style.baseY, style.wireStep, style.skirt, style.glowStrength, style.ambient);

  let dead = false;
  let raf = 0;
  let dragging = false;
  let lastX = 0;
  let lastY = 0;
  let velAz = 0;
  let velEl = 0;
  let lastMove = 0;
  let grid: [number, number, Float32Array, Float32Array] | null = null;

  const drawFrame = () => {
    raf = 0;
    if (dead) return;
    // Glide on after the pointer lets go; until then the pointer itself turns the camera.
    if (!dragging && (Math.abs(velAz) > 1e-4 || Math.abs(velEl) > 1e-4)) {
      wasm.orbit(velAz, velEl);
      velAz *= 0.86;
      velEl *= 0.86;
      opts.onCamera?.();
      schedule();
    }
    if (!grid) return;
    try {
      wasm.render();
    } catch (e) {
      opts.onError?.(e instanceof Error ? e : new Error(String(e)));
    }
  };

  const schedule = () => {
    if (!raf && !dead) raf = requestAnimationFrame(drawFrame);
  };

  const onDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    dragging = true;
    velAz = 0;
    velEl = 0;
    lastX = e.clientX;
    lastY = e.clientY;
    canvas.setPointerCapture(e.pointerId);
    canvas.style.cursor = "grabbing";
  };
  const onMove = (e: PointerEvent) => {
    if (!dragging) return;
    const dx = e.clientX - lastX;
    const dy = e.clientY - lastY;
    lastX = e.clientX;
    lastY = e.clientY;
    lastMove = e.timeStamp;
    velAz = -dx * 0.006;
    velEl = dy * 0.006;
    wasm.orbit(velAz, velEl);
    opts.onCamera?.();
    schedule();
  };
  const onUp = (e: PointerEvent) => {
    if (!dragging) return;
    dragging = false;
    canvas.style.cursor = "grab";
    // Held still before letting go: stay there.
    if (e.timeStamp - lastMove > 80) velAz = velEl = 0;
    schedule();
  };
  const onWheel = (e: WheelEvent) => {
    e.preventDefault();
    wasm.zoom(e.deltaY > 0 ? 1.09 : 1 / 1.09);
    opts.onCamera?.();
    schedule();
  };
  const onDbl = () => {
    wasm.setCamera(0.62, 0.78, 3.1, 0, 0, 0);
    velAz = 0;
    velEl = 0;
    opts.onCamera?.();
    schedule();
  };

  canvas.addEventListener("pointerdown", onDown);
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerup", onUp);
  canvas.addEventListener("pointercancel", onUp);
  canvas.addEventListener("wheel", onWheel, { passive: false });
  canvas.addEventListener("dblclick", onDbl);

  const ro = new ResizeObserver(() => {
    if (dead) return;
    const ratio = Math.min(2, globalThis.devicePixelRatio || 1);
    const w = Math.max(1, Math.round((container.clientWidth || 1) * ratio));
    const h = Math.max(1, Math.round((container.clientHeight || 1) * ratio));
    canvas.width = w;
    canvas.height = h;
    wasm.resize(w, h);
    opts.onCamera?.();
    schedule();
  });
  ro.observe(container);

  return {
    get backend() {
      return wasm.backend();
    },
    setGrid(cols, rows, heights, colorsRgb) {
      wasm.setGrid(cols, rows, heights, colorsRgb);
      grid = [cols, rows, heights, colorsRgb];
      schedule();
    },
    setStyle(next) {
      Object.assign(style, next);
      wasm.setStyle(style.zScale, style.baseY, style.wireStep, style.skirt, style.glowStrength, style.ambient);
      // Heights, walls and wires are part of the mesh.
      if (grid) wasm.setGrid(...grid);
      schedule();
    },
    setCamera(az, el, dist, target = [0, 0, 0]) {
      wasm.setCamera(az, el, dist, target[0], target[1], target[2]);
      opts.onCamera?.();
      schedule();
    },
    resetCamera: onDbl,
    project(x, y, z) {
      const w = container.clientWidth || 1;
      const h = container.clientHeight || 1;
      const out = wasm.project(x, y, z, w, h);
      return [out[0] ?? 0, out[1] ?? 0, out[2] ?? 2];
    },
    render: schedule,
    destroy() {
      dead = true;
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
      canvas.removeEventListener("pointerdown", onDown);
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerup", onUp);
      canvas.removeEventListener("pointercancel", onUp);
      canvas.removeEventListener("wheel", onWheel);
      canvas.removeEventListener("dblclick", onDbl);
      canvas.remove();
      wasm.free();
    },
  };
}
