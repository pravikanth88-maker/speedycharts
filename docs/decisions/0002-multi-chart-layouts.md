# 0002: Multi-chart layouts: one engine and canvas per chart, for now

- **Status:** Accepted, to revisit if a layout needs more charts than the browser allows GPU contexts.
- **Date:** 2026-12-19
- **Milestone:** M6

## Context

The architecture (section 6.1) planned **one canvas per window**: every chart of a layout drawn by one engine in one worker, through viewports and scissor rectangles. The reason was the browser's limit on GPU contexts per page, and not paying for a GPU device per chart.

M6 needed layouts of 1, 2, 3, 4, 6 and 8 charts with linked symbol, timeframe, crosshair and time range. Two ways to build that:

1. **One engine per chart** (what exists): each chart keeps its own worker, engine and canvas. The app links them by passing small messages: the time under the crosshair, and the time range on screen.
2. **One shared surface**: split the engine into a renderer shared by many chart states, render each chart into its own viewport of one canvas, route input by position, and keep each chart's last image (a swap chain doesn't keep the previous frame, so one changed chart would otherwise mean redrawing all of them).

## Decision

Option 1 for M6.

- **Parallel.** Each chart's worker runs on its own core. With option 2, one worker would compute every chart's frame in turn: eight charts at about 1.5 ms each come close to a 120 Hz frame budget on one core.
- **Idle charts cost nothing.** A chart redraws only when it changes. One shared surface would need a cached image per chart to keep that.
- **Within limits.** Eight WebGPU devices, or eight WebGL2 contexts (Chromium allows 16), work in WebView2 and Chromium.
- **No engine refactor.** Linking needed four small engine calls: `setLinkedTime`, `hoverTime`, `setViewTimes` and `viewTimes` (plus a version that changes only when the user moves the view, so linked charts never echo each other's moves).

## Measured

Dev browser, worker host, WebGPU, integrated GPU, 1920 × 1080 at DPR 1.5. Eight charts, each with a 200,000 trades/s replay; the first chart also has EMA 20 and RSI 14 (each chart is about 700 × 720 physical pixels). The active chart:

| Measure | Result |
|---|---|
| Frame rate | 60 fps |
| Frame interval p50 / p99 | 16.67 / 17.06 ms |
| Engine CPU p50 / p99 | 1.39 / 2.24 ms |
| Dropped frames | 0 |

That meets M6's 8 ms p99 target.

## Revisit when

- Layouts need more than about 12 charts, or small multiples (dozens of sparklines), where per-chart GPU contexts and memory become the limit.
- Native windows (no browser limit, but one device per window is still cheaper).

Option 2 then becomes a renderer that draws several chart states into viewports. The engine's chart state is already separate from the renderer in all but name.
