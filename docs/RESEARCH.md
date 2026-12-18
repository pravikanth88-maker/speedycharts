# Research: what chart users struggle with, and what similar projects do

December 2026. Inputs: user reviews and forums, GitHub issues and discussions, and source/docs of the two closest projects (Mochart and ChartGPU). Review-site complaints are anecdotal; they show themes, not frequencies.

## 1. Problems users report

### Retail charting platforms (TradingView and similar)
| Problem | Evidence |
|---|---|
| **Paywalled limits**: free tiers cap indicators per chart (2), charts per tab (1), alerts (3) and drawings per chart (30); "useful features locked behind multiple paywalls" | [Deepvue comparison](https://deepvue.com/compare/tradingview-alternatives/), user reviews |
| **Rendering lag**: "incredible amounts of lag when rendering candlesticks" | Reddit thread quoted in the Deepvue comparison |
| **Data delay users don't notice**: a feed delayed by 15 minutes without the user realising; data lagging other platforms | [Trustpilot reviews](https://au.trustpilot.com/review/tradingview.com) |
| **Stale broker state on the chart**: closed positions not removed until reload; order sync problems | [Broker reviews on TradingView](https://in.tradingview.com/broker/TradeZero/reviews), [Vantage reviews](https://www.tradingview.com/broker/VantageMarkets/reviews/) |

Known community issues from general experience (not from the sources above): **repainting** indicators and strategies whose past values change, so backtests look better than reality; **lock-in**, because scripts, drawings and data can't be moved out; no offline use; limited replay; poor visibility of bad ticks, gaps and unadjusted corporate actions.

### Developers embedding charts (lightweight-charts and similar)
| Problem | Evidence |
|---|---|
| **No built-in drawing tools.** Maintainers steer requests to plugins, and the community fills the gap with third-party plugins that break across versions | [lightweight-charts #1449](https://www.github.com/tradingview/lightweight-charts/issues/1449), [drawing plugin #1866](https://github.com/tradingview/lightweight-charts/discussions/1866), [line-tools (deprecated → v5)](https://github.com/difurious/lightweight-charts-line-tools) |
| **Multiple panes** were requested for years (issue #50) and filled by community forks before arriving in v5 | [v5 release notes](https://tradingview.github.io/lightweight-charts/docs/release-notes) |
| Price-positioned markers, syncing more than two charts, popups next to candles | [lightweight-charts issues](https://WWW.GITHUB.COM/tradingview/lightweight-charts/issues), [Python wrapper issues](https://www.Github.com/louisnw01/lightweight-charts-python/issues) |

### GPU charting libraries (from the ChartGPU Show HN thread)
| Problem | Evidence |
|---|---|
| **Downsampling that hides peaks** (LTTB). The uPlot maintainer warned it "has a risk of eliminating important peaks"; others suggested min/max envelopes | [HN thread](https://hn.svelte.dev/item/46706528) |
| **No fallback** when WebGPU is missing or blocklisted (Firefox Linux, some Chrome setups, older Safari, weak Android GPUs) | HN thread |
| **Burning CPU when idle** (a render loop running at 60 fps with nothing changing) | HN thread; fixed in ChartGPU 0.1.5 |
| **Benchmark claims without methodology**: users measured 35 fps where 60 was claimed; competitors disputed numbers | HN thread |
| **Browser limits on GPU contexts** make multi-chart dashboards hard | HN thread (uPlot maintainer) |
| Concern about **AI-generated code quality** in a fast-moving single-maintainer repo | HN thread |

## 2. The two closest projects

| | **Mochart** | **ChartGPU** |
|---|---|---|
| Repo | [monapochi/mochart](https://github.com/monapochi/mochart) | [ChartGPU/ChartGPU](https://github.com/ChartGPU/ChartGPU) |
| License | **Business Source License 1.1** (not open source; free for non-commercial and orgs < 10 people; converts to MIT after 4 years) | MIT |
| Maturity | 0.1.0-beta.1, 1 star, no releases, single author; last commit seen April 2026 | v0.4.0, ~3.3k stars, ~710 commits, mostly one maintainer; active October 2026 |
| Stack | Rust/WASM data engine + WebGPU, **one Web Worker** with OffscreenCanvas; SharedArrayBuffer control block from main thread | TypeScript + WebGPU, **main thread**. Worker/OffscreenCanvas mode existed and was **removed** in 0.2.0–0.2.4 |
| Fallback | None found (WebGPU only) | None ("host app must gate unsupported browsers") |
| Downsampling | Not documented | LTTB by default (also average/min/max), GPU compute decimation |
| f32 precision | Not documented | Rebases epoch-ms; several precision bugs fixed over 2026 |
| Text | Canvas 2D HUD in the worker | DOM overlay for labels |
| Anti-aliasing | None (argues MSAA costs too much VRAM) | 4x MSAA |
| Finance features | Candles, line, area; SMA/EMA/BB/RSI/MACD; sub-pane | Candles, OHLC; crosshair, annotations, chart sync; multi-Y axes |
| Missing for traders | Drawing tools, streaming API, data feeds, session-aware time axis | Indicators, drawing tools, panes, volume series, session/weekend gaps |
| Benchmarks | "1M+ bars at 60 fps", no method published | Harness in repo; tested against SciChart's performance suite; hardware not stated |

### What we take from them
1. **The rendering idea is validated**: instanced draws, columnar typed arrays, render only when dirty.
2. **Mochart's one-worker design.** They started with three threads (main, data, render) and collapsed to one worker. Our design already uses a single worker; keep it that way.
3. **ChartGPU removed its worker mode.** The reason isn't documented. Running in a worker is our central bet, so it gets a go/no-go test in M0, and the engine is built to run on the main thread too (see 4).
4. **f32 precision is a real, recurring bug source.** ChartGPU fixed epoch-ms precision bugs repeatedly through 2026. Our bar-index x axis and per-chunk price origin avoid that class of bug by design.
5. **Use min/max LOD, not LTTB**, for financial data. Never hide a high or low.
6. **Publish benchmark methodology** (hardware, browser, dataset, runs, warm-up). Neither project does this fully, and it is what made people doubt ChartGPU's claims.
7. **Third-party benchmark:** SciChart's JavaScript Chart Performance Suite, which ChartGPU tuned against, gives a recognised yardstick.

### Contribute to them instead?
No. Mochart's license is not open source and the project has no community. ChartGPU is a general-purpose TypeScript chart library on the main thread, without the trading features (indicators, drawings, panes, session axis, data feeds) that make up most of SpeedyCharts's work. Its MIT code and benchmark harness are good references.

## 3. Where SpeedyCharts can be better (beyond speed)

| # | Differentiator | Answers which problem | Where in the roadmap |
|---|---|---|---|
| 1 | **No limits.** Unlimited charts, indicators, drawings, alerts, layouts, replay. Local, free, open source | Paywalled limits | Architecture already; never add caps |
| 2 | **Data you can trust and see.** Every chart shows its data state: live / delayed / stale / replay, last tick age, source. Gaps, bad ticks and unadjusted corporate actions are marked on the chart | Unnoticed delays, silent bad data | M3 (feed status), M6 (data health overlay) |
| 3 | **No repainting, guaranteed.** Indicators mark values on the forming bar as provisional; confirmed values never change. Same indicator code powers backtests (in apps that embed SpeedyCharts) | Repainting indicators, backtests that lie | M4 |
| 4 | **Drawing tools built in**, not plugins: full set, synced across timeframes, layouts and windows, stored locally, exportable | Missing drawings, plugin breakage, drawing caps | M5 |
| 5 | **Market-aware time axis.** Exchange sessions and holidays (including special sessions such as Muhurat trading), session breaks, adjusted/unadjusted toggle, futures roll markers on continuous contracts | Wrong gaps, misleading adjusted data | M2 (axis), M6 (adjustments, rolls) |
| 6 | **Own your data.** Everything in open formats (Parquet, SQLite); export bars, drawings and layouts any time; no account needed | Lock-in | M3, M6 |
| 7 | **Works everywhere.** WebGL2 fallback when WebGPU is unavailable | GPU libraries failing on many machines | M0 |
| 8 | **Honest benchmarks.** Published methodology and raw results, against lightweight-charts, ChartGPU and the SciChart suite | Unverifiable speed claims | M0 harness, M7 publication |
| 9 | **Multi-monitor workspaces.** Tear-off chart windows with linked symbol/crosshair/time | Single-window tools | After 0.1 |
| 10 | **Keyboard-first and accessible.** Full keyboard control, command palette, readable price/indicator summaries for screen readers | Rarely addressed by GPU chart libraries | M6 |

## 4. Architecture decision

**Proceed with the current architecture**, with four adjustments:

1. **Thread-agnostic engine.** The engine talks to a `Host` interface (surface, clock, input, messages). The worker host is the default; a main-thread host is kept working from M0, so if the worker path hits a WebView limitation (the likely reason ChartGPU dropped theirs), we switch hosts without redesigning.
2. **M0 is a go/no-go spike** for WebGPU + OffscreenCanvas in a worker inside WebView2 (Windows) and WKWebView (macOS): frame pacing, input latency, resize/DPR changes, device loss, multiple windows. Results decide the default host.
3. **Shared-memory control block for input and viewport** (as Mochart does): pointer and wheel state written into a SharedArrayBuffer and read by the worker each frame, instead of one message per event. Keeps input-to-photon at one frame.
4. **Benchmark baselines widened** to lightweight-charts, ChartGPU and the SciChart performance suite, with published methodology.
