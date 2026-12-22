# @speedycharts/react

Thin React wrapper around [@speedycharts/chart](https://www.npmjs.com/package/@speedycharts/chart) (GPU financial charts running in a Web Worker by default).

## Usage

```tsx
import { SpeedyChart, type BarData } from "@speedycharts/react";

export function MyChart({ bars }: { bars: BarData }) {
  return (
    <div style={{ width: "100%", height: 500 }}>
      <SpeedyChart
        bars={bars}
        look={{ style: "candles", scale: "linear", volume: "pane", theme: "dark" }}
        onHover={(time) => console.log("hover", time)}
      />
    </div>
  );
}
```

A `ref` gives the chart's handle (`setIndicator`, `updateLive`, `drawing`, …). With Vite, add `optimizeDeps: { exclude: ["@speedycharts/chart"] }` to the config, so the dev server finds the worker.

See [Embedding](https://github.com/pravikanth88-maker/speedycharts/blob/main/docs/EMBEDDING.md). License: MIT OR Apache-2.0.
