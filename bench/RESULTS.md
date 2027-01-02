# Benchmarks

How fast SpeedyCharts opens and moves a chart, next to [lightweight-charts](https://github.com/tradingview/lightweight-charts), TradingView's open-source library. This says nothing about TradingView's own website or its commercial charting library, which were not measured.

## Results against lightweight-charts

2026-12-24, optimised build, lightweight-charts 5.4.0, Chrome 159 on Windows 11, integrated Intel graphics, 60 Hz, scale 150%, chart 1000 × 560 CSS pixels.

| Bars | Open: SpeedyCharts | Open: lightweight-charts |
|---|---|---|
| 10,000 | 102 ms | **25 ms** |
| 100,000 | **84 ms** | 229 ms |
| 1,000,000 | **185 ms** | 3,322 ms |

Processor time per frame while zooming and moving the pointer, p50 / p99:

| Bars | SpeedyCharts, page | SpeedyCharts, engine (in a worker) | lightweight-charts, page |
|---|---|---|---|
| 10,000 | 0.12 / 0.42 ms | 0.78 / 1.96 ms | 0.86 / 1.97 ms |
| 100,000 | 0.10 / 0.23 ms | 0.65 / 2.51 ms | 1.52 / 2.68 ms |
| 1,000,000 | 0.09 / 0.17 ms | 0.63 / 1.50 ms | 7.00 / 12.06 ms |

- **Both held 60 frames a second in every test.** On a 60 Hz screen nobody would have seen a difference while zooming; the difference is how much time is left for the rest of the page.
- With 1,000,000 bars SpeedyCharts opened about 18 times faster. **With 10,000 bars lightweight-charts opened 4 times faster**, because SpeedyCharts starts a worker and its engine first.
- Widest view reached, in bars: SpeedyCharts 18,130, 110,010 and 222,055; lightweight-charts about 1,880 each time (its `minBarSpacing` was left at 0.5). So SpeedyCharts had more bars in view.

**How far to trust this:** one computer, one browser, and one clean run. Two runs before it were disturbed by other work on the computer and are not used. Repeat it before quoting it.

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
- **Page:** time the page's thread is busy in a frame, from before the input until a message posted then is delivered, including the libraries' own frame callbacks, which is where lightweight-charts draws.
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

## Plot, LTTB & density benchmark (Rust release)

2027-01-02, Windows 11, single run of `cargo run --release -p speedycharts-plot --example bench_suite` (CPU path, matching `shaders/density.wgsl` math):

| Workload | Measured time | Output |
|---|---|---|
| LTTB `100,000 -> 2,000` pts | 0.18 ms | 2,000 pts |
| LTTB `1,000,000 -> 2,000` pts | 1.77 ms | 2,000 pts |
| `bin_density` `100,000 -> 128x64` | 0.53 ms | 8,192 bins |
| `bin_density` `1,000,000 -> 128x64` | 5.36 ms | 8,192 bins |
| `scatter_density` scene (`50,000` pts, JSON) | 35.15 ms | 3,108 marks |
| 12-chart dashboard scene build | 1.21 ms | 958 marks |
