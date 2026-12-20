# @speedycharts/react

Thin React wrapper around `@speedycharts/chart` (GPU financial charts running in a Web Worker by default).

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
