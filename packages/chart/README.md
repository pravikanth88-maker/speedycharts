# @speedycharts/chart

GPU financial charts that run off the main thread: Rust and WebGPU (WebGL2 fallback) in a Web Worker.

```js
import { createChart } from "@speedycharts/chart";

const chart = createChart(document.getElementById("chart"), { look: { theme: "dark" } });
chart.setBars({ symbol: "DEMO", detail: "1d", utcOffsetSecs: 0, time, open, high, low, close, volume });
await chart.ready;
```

`time` is a `Float64Array` of UTC seconds, ascending; the others are `Float64Array`s of the same length. The container needs a height. Call `chart.destroy()` when done.

With Vite, add `optimizeDeps: { exclude: ["@speedycharts/chart"] }` to the config, so the dev server finds the worker.

See [Embedding](https://github.com/pravikanth88-maker/speedycharts/blob/main/docs/EMBEDDING.md) for live data, indicators, drawings and React. License: MIT OR Apache-2.0.
