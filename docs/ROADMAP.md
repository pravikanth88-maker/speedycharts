# fastchart roadmap

Milestones are ordered by dependency. Each has a concrete "done when" so progress is measurable. There are no dates: a milestone is done when its checks pass. See [ARCHITECTURE.md](ARCHITECTURE.md) for the design these build.

Legend: **P0** must have for the milestone, **P1** should have, **P2** nice to have.

---

## M0: Foundation

Set up the repo so every later change is built, tested and measured.

- P0 Cargo workspace with the crate skeletons from the architecture doc; pnpm workspace for `packages/*`.
- P0 Tauri 2 desktop shell (`apps/desktop`) that opens a window with the React app.
- P0 Chart worker: transfer an `OffscreenCanvas`, init wgpu (WebGPU, fall back to WebGL2), clear to a colour, draw one triangle.
- P0 `Host` interface with **WorkerHost** and **MainThreadHost**, both rendering the same scene; startup option to choose.
- P0 **Go/no-go spike** for the worker path in WebView2 (Windows) and WKWebView (macOS): frame pacing, input latency via the SharedArrayBuffer control block, resize and DPR changes, GPU device loss, two windows open. Write the findings into `docs/decisions/0001-render-host.md` and pick the default host.
- P0 Debug overlay: backend in use, adapter name, frame time graph (CPU and GPU where available), dropped-frame counter.
- P0 CI (GitHub Actions): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, wasm build, `pnpm lint`, `pnpm test`, `cargo deny`.
- P1 Bench harness skeleton: synthetic OHLCV generator (random walk with realistic gaps and volume), 10k / 100k / 1M / 10M bar datasets.
- P1 `CONTRIBUTING.md`, issue templates, PR template, code of conduct.

**Done when:** the desktop app shows a WebGPU-rendered triangle from the worker with the overlay visible, the render-host decision is recorded, and CI is green on Windows, macOS and Linux.

## M1: Candles that move

- P0 `fastchart-model`: bar-index scale, price scale (linear), chunked SoA series, price origin per chunk.
- P0 Candle pipeline (instanced, storage buffer), pixel-snapped wicks.
- P0 Camera: drag pan with kinetic scrolling, wheel zoom around cursor, price-axis drag, double-click reset, auto-fit price range.
- P0 Axes: price axis and time axis with "nice" tick generation (2D text layer), date/time label formats per zoom.
- P0 Crosshair with price/time tags.
- P0 Load bars from Parquet/CSV (native) and pass to the worker as transferable columns.
- P1 OHLC bar style, hollow candles, theme (dark/light).

**Done when:** a 1M-bar chart pans and zooms with frame time p99 < 4 ms on the reference machine, and the bench harness records it.

## M2: Zoomed out, many panes

- P0 LOD pyramid (incremental CPU build), level selection, min/max correctness tests.
- P0 Line, area, baseline, histogram series; volume pane.
- P0 Multiple panes per chart with resizable separators; per-pane price scales; log and percent scales.
- P0 GPU buffer residency (LRU eviction of off-screen chunks).
- P1 Heikin-Ashi and Renko-style transforms as derived series.
- P1 Golden-image tests in CI.

**Done when:** zooming from 10 years of 1-minute bars to a single day is smooth (p99 < 4 ms throughout), and zoomed-out candles show the same extremes as brute force.

## M3: Live data

- P0 `fastchart-feed`: `Source` trait, normalised `Tick`/`Bar`, tick → bar aggregation for 1s…1M with session rules, bounded channels, stale detection.
- P0 Binance adapter (public trades + klines) as the first live source.
- P0 Live tail updates in the engine (edit-in-place last bar, append new bars, tail chunk re-upload).
- P0 History + live merge, gap backfill on reconnect.
- P0 `fastchart-store`: DuckDB bar store over Parquet files, SQLite app store.
- P0 **Data-state badge on every chart**: live / delayed / stale / replay, source name, age of the last tick. Never draw stale data as if live.
- P1 Feed status UI (connected / lagging / stale) per symbol.
- P1 Recorded-feed replay tool for soak tests.

**Done when:** a BTC/USDT 1-second chart runs live for 8 hours with flat memory, and a 200k ticks/s replay into a visible chart drops zero frames.

## M4: Indicators

- P0 `fastchart-ta` with the `Indicator` trait (batch + incremental + `revise_last`).
- P0 v1 set: SMA, EMA, WMA, RSI, MACD, ATR, Bollinger, Donchian, Keltner, session VWAP, Supertrend, Stochastic, ADX, OBV, volume MA.
- P0 Parity tests (batch vs incremental vs reference values) for all of the above.
- P0 **No-repaint guarantee**: values on the forming bar drawn as provisional (distinct style); a test proves closed-bar values never change as new ticks arrive.
- P0 Indicator UI: add/remove, parameters dialog, overlay vs own pane, colours.
- P1 Indicator-on-indicator (e.g. EMA of RSI).

**Done when:** every v1 indicator passes parity within 1e-9 relative, and adding five indicators to a 1M-bar live chart keeps p99 frame time under target.

## M5: Drawing tools

- P0 Tools: trendline, ray, extended line, horizontal/vertical line, rectangle, parallel channel, Fibonacci retracement, text note, price range, date range.
- P0 Create/select/move/resize with handles, snapping to OHLC (magnet mode), undo/redo.
- P0 R-tree hit-testing; drawings persisted per instrument in SQLite.
- P1 Drawing templates and styles; lock/hide; drawings shared across timeframes.

**Done when:** a chart with 1,000 drawings hit-tests in < 0.1 ms and stays inside frame targets.

## M6: The daily-use app

- P0 Multi-chart layouts (1, 2, 3, 4, 6, 8 grids) in one surface; sync of symbol, interval, crosshair and time.
- P0 Instrument master + symbol search (fuzzy), watchlists.
- P0 Kite Connect adapter (user's own API key; daily login via the broker's official flow; tokens in OS keychain).
- P0 NSE and MCX bhavcopy importers (EOD per-contract history).
- P0 Command palette, keyboard shortcuts, saved layouts and workspaces.
- P1 Optional ClickHouse store backend (`fastchart-store-clickhouse`) behind the `BarStore`/`AppStore` traits; default stays DuckDB + SQLite.
- P1 Bar replay mode (step / play at speed through history with live-like updates).
- P0 **Data health overlay**: gaps, suspect bars (outliers, likely unadjusted corporate actions) marked on the chart; adjusted/unadjusted price toggle; roll markers on continuous futures.
- P0 Export: bars (CSV/Parquet), drawings and layouts (JSON).
- P1 Keyboard-only operation for every chart action; screen-reader summaries of price and indicator values under the cursor.
- P1 Settings UI, theming.

**Done when:** an 8-chart live layout meets the 8 ms p99 target, and the app is usable as a daily charting tool for Indian markets and crypto.

## M7: Release 0.1

- P0 Installers for Windows (MSI), macOS (DMG), Linux (AppImage) via Tauri; auto-update channel.
- P0 `@fastchart/chart` and `@fastchart/react` packages published (pre-release), with examples.
- P0 `bench/RESULTS.md` with published numbers and full methodology against lightweight-charts, ChartGPU and the SciChart performance suite.
- P0 User docs: getting started, adding a data source, embedding the engine.

**Done when:** a new user can install, connect a source, and chart within five minutes, and the npm packages embed in a fresh Vite app.

---

## After 0.1 (unordered backlog)

- MSDF text rendering in WebGPU.
- Volume profile (visible range, session), footprint charts from ticks.
- Order-book heatmap pipeline.
- Alerts (price, indicator, drawing crossing) evaluated in the feed hub.
- Plugin indicators as sandboxed WASM components.
- Python bindings for `fastchart-ta` (PyO3).
- MCP server so AI assistants can open charts, add indicators, draw levels and take snapshots (view-only).
- More adapters: Upstox, Dhan, Angel One, Alpaca, Polygon, Interactive Brokers.
- Native host mode (wgpu window, no WebView) for a maximum-performance viewer.
- Chart export (PNG/SVG), snapshot sharing.
- Multi-monitor workspaces: tear-off chart windows with linked symbol, crosshair and time.

## Risks and mitigations

| Risk | Mitigation |
|---|---|
| WebGPU driver issues on older GPUs | WebGL2 fallback via wgpu from M0; capability probe in the overlay |
| `OffscreenCanvas` + WebGPU in a worker behaves differently across WebView engines (ChartGPU removed its worker mode) | Go/no-go spike in M0; thread-agnostic `Host` so the main-thread host is a drop-in fallback |
| WASM ↔ JS message overhead on high-rate input | Fixed-size binary messages; batch per frame; measure in M1 |
| Text layer cost in dense layouts | Measure from M1; MSDF path ready as the next step |
| Broker API terms and rate limits | Adapters respect documented limits; no credential automation; users bring their own keys |
| Scope creep toward a trading platform | Trading stays out of fastchart; it lives in applications that embed it |
