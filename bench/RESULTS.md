# Benchmarks

**There are no comparison figures yet.** The method and the program are here; the figures have to come from an optimised build on a computer at rest, and that run has not been done. The numbers below are SpeedyCharts alone.

## SpeedyCharts, measured while developing

Development build of the engine (lightly optimised, with checks on), Chromium inside the desktop app, integrated GPU, WebGPU, engine in a worker. "Engine" is the processor time the engine needs for one frame.

| Scene | Frame rate | Engine p50 | Engine p99 |
|---|---|---|---|
| 1,000,000 bars, fully zoomed out | 60 fps | 0.70 ms | 1.06 ms |
| Replay of 200,000 trades/s into 1,000,000 one-second bars with EMA, Bollinger, Supertrend, RSI and MACD, normal zoom | 60 fps, none dropped | 1.34 ms | 2.27 ms |
| The same, fully zoomed out | 60 fps | 1.23 ms | 1.63 ms |

GPU time is not included.

## Comparison

`packages/bench` shows the same bars in SpeedyCharts and in [lightweight-charts](https://github.com/tradingview/lightweight-charts), one after another, and gives both the same input.

- **Data:** 10,000, 100,000 and 1,000,000 one-minute bars of a repeatable random walk, with volume. Chart size 1000 × 560 CSS pixels.
- **Input:** for five seconds, in every frame, a pointer move and a wheel turn at the pointer: 1.25 s out, 1.25 s in, and again. Events are made by the page and sent to the library's own canvas.
- **Open:** from creating the chart until the second frame after its bars are loaded. Each library has shown one chart before, so loading its code is not counted. For lightweight-charts this includes making its row objects from the columns; for SpeedyCharts it includes starting a worker and compiling the engine for this chart.
- **Frame:** time between the page's animation frames.
- **Page:** time the page's thread is busy in a frame, from before the input until a message posted then is delivered. lightweight-charts draws within this time.
- **Engine:** SpeedyCharts' own processor time for a frame, in its worker. The page doesn't wait for it, but it is work: compare lightweight-charts' *page* with SpeedyCharts' *page plus engine*.

What it does not measure: GPU time, memory, power, touch input, and how the charts look. The libraries don't draw the same picture when many bars share a pixel.

### Run it

```sh
pnpm build:wasm
pnpm --filter @speedycharts/bench start
```

Open http://localhost:5177 in a normal browser window, with the computer on mains power, and leave window and mouse alone until it says "Done" (about a minute). Do it three times. Report all three, with the browser's version, processor, GPU, screen refresh rate and scale, and the commit.

Don't use `pnpm build:wasm:dev`: its engine is about a hundred times larger and slower to start. Don't run it in an embedded browser pane, which may hold back frames.

### Not compared

- **SciChart** has a commercial licence with its own terms for benchmarks; its public performance suite is a set of demos for its own chart.
- **ChartGPU** still has to be added.

## Frame pacing

The app has a second bench, SpeedyCharts only: worker and main thread, WebGPU and WebGL2, with and without a busy page. Open the app with `?bench=1`; raw results go to `bench/results/`, which git ignores.
