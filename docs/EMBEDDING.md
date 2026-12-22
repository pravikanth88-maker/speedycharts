# Embedding the chart

For a ready-made tag with its own data loading, see [Widgets](WIDGETS.md). This page is about using the engine in your own application.

| Package | For |
|---|---|
| `@speedycharts/chart` | Any TypeScript or JavaScript application |
| `@speedycharts/react` | React 18 or newer |

The packages are not on npm yet. Until they are, build them (`pnpm build:wasm`, `pnpm build:packages`), run `pnpm pack` in `packages/chart` and `packages/react`, and install the two files.

They are ES modules that load a worker and a WASM file next to them, so use a bundler that understands `new URL(…, import.meta.url)`: Vite, webpack 5, Rspack, Parcel. With Vite, keep the dev server from moving the files:

```js
// vite.config.js
export default { optimizeDeps: { exclude: ["@speedycharts/chart"] } };
```

## A chart

```js
import { createChart } from "@speedycharts/chart";

const chart = createChart(document.getElementById("chart"), {
  look: { theme: "dark", style: "candles", scale: "linear", volume: "overlay" },
});
chart.setBars({ symbol: "ACME", detail: "NYSE · 1D", utcOffsetSecs: -18000, time, open, high, low, close, volume });
const { backend } = await chart.ready; // "WebGPU" or "WebGL2"; rejects when there is no GPU
```

- The container needs a height.
- Every column is a `Float64Array` of the same length; `time` is UTC seconds, oldest first.
- **`setBars` takes the arrays**: they move to the worker and are empty afterwards. Pass copies (`time.slice()`) if you need them.
- `chart.destroy()` frees the worker and the GPU memory.

## React

```jsx
<SpeedyChart ref={chart} bars={bars} look={{ theme: "dark" }} style={{ height: 480 }} onReady={…} onError={…} />
```

`bars` is copied, so your arrays stay usable; a new `bars` object replaces the series. Everything else goes through the ref, which is the same handle `createChart` returns.

## Live data

Send newer bars as they change. The badge on the chart shows the state you report.

```js
chart.updateLive({
  source: "My feed", kind: "live", connected: true, ageMs: 0,
  bars: { time: Float64Array.of(t), open: Float64Array.of(o), high: Float64Array.of(h), low: Float64Array.of(l), close: Float64Array.of(c), volume: Float64Array.of(v) },
});
chart.updateLive({ source: "My feed", kind: "live", connected: false, ageMs: 20_000 }); // the connection is gone
```

A bar with the time of the last one replaces it; later ones are added. Only the changed end is computed again.

## Indicators, drawings, pictures

```js
chart.setIndicator(1, { kind: "ema", params: [20] });   // 1 is your own id
chart.removeIndicator(1);
console.log(await chart.indicatorCatalog);              // kinds, parameters, defaults

chart.drawing({ op: "tool", tool: "trendline" });       // the user draws the next one
chart.drawing({ op: "load", doc: savedJson });          // `onDrawings` gives you the JSON to save

const picture = await chart.capture();                  // an ImageBitmap
```

## Other chart types

105 types (bars, pies, treemaps, heatmaps, Sankey, 3D and more) are in a separate WebAssembly file, loaded when you first ask for it. They draw once from the data you give:

```js
import { loadPlots, paintPlot, plotTip } from "@speedycharts/chart";

const plots = await loadPlots();
const spec = { type: "bar", data: [{ city: "Pune", sales: 12 }, { city: "Delhi", sales: 19 }], width: 640, height: 360 };
const scene = plots.draw(spec);                         // throws if the description is wrong
paintPlot(canvas, scene);
canvas.onmousemove = (e) => console.log(plotTip(scene, e.offsetX, e.offsetY));
const svg = plots.svg(spec);                            // a standalone picture
console.log(plots.types());                             // every type, what it reads, an example
```

## Many charts, headers, policy

- `shareWorker: true` puts charts on one worker and one GPU device. `setPaused(true)` stops one that can't be seen.
- With the headers `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`, input goes through shared memory. Without them it goes through messages; nothing else changes.
- `host: "main"` runs the engine on the page, for policies that forbid workers.
- Content-Security-Policy: see [Widgets](WIDGETS.md#security-policy-headers-limits).

## From Rust

`speedycharts-engine` draws into any `wgpu` surface and has no browser dependency; `speedycharts-wasm` shows how to drive it. The crates are not on crates.io and their interfaces still change.
