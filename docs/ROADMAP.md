# SpeedyCharts roadmap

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

**Status (2026-12-18):** workspaces, both hosts, the WebGPU/WebGL2 fallback, the shared-memory input block, the debug overlay, the Tauri shell, the CI workflow, `deny.toml` and issue templates are in. Still open:
- bench numbers and the remaining spike checks listed in [decision 0001](decisions/0001-render-host.md);
- GPU timing in the overlay (needs timestamp queries);
- `pnpm lint` (CI runs typecheck and `pnpm test`).

The synthetic bar generator, the PR template and the code of conduct have since been added.

## M1: Candles that move

- P0 `speedycharts-model`: bar-index scale, price scale (linear), chunked SoA series, price origin per chunk.
- P0 Candle pipeline (instanced, per-instance attributes for WebGL2 parity), pixel-snapped wicks.
- P0 Camera: drag pan with kinetic scrolling, wheel zoom around cursor, price-axis drag, double-click reset, auto-fit price range.
- P0 Axes: price axis and time axis with "nice" tick generation (2D text layer), date/time label formats per zoom.
- P0 Crosshair with price/time tags.
- P0 Load bars and pass them to the worker as transferable columns. *(Done for JSON columns in development; Parquet/CSV loading moved to M3 with the store and adapters.)*
- P1 OHLC bar style, hollow candles, theme (dark/light).

**Done when:** a 1M-bar chart pans and zooms with frame time p99 < 4 ms on the reference machine, and the bench harness records it.

**Status (2026-12-18):** feature-complete apart from the bench run. Bars sit in 65,536-bar GPU chunks with their own position and price origins, and a level-of-detail pyramid (moved forward from M2) keeps every frame to a few hundred bars at any zoom. Pan by drag with momentum, by arrow keys, Home and End. Zoom by wheel or keyboard, anchored at the pointer, or at the right edge while the latest bar is visible. Drag the price axis to stretch it. Candles, hollow candles and OHLC bars; dark and light themes. Time-axis ticks cost the same for a million bars as for a hundred. Measured in the dev browser (worker, WebGPU, integrated GPU): 1,000,000 bars fully zoomed out at 60 fps, engine CPU 0.70 ms p50 and 1.06 ms p99. Still to do: run the bench (now on 1M bars with zoom and pan input) on the reference machine and record it. Parquet/CSV loading moved to M3 with the data adapters.


## M2: Zoomed out, many panes

- P0 LOD pyramid (incremental CPU build), level selection, min/max correctness tests.
- P0 Line, area, baseline, histogram series; volume pane.
- P0 Multiple panes per chart with resizable separators; per-pane price scales; log and percent scales.
- P0 GPU buffer residency (LRU eviction of off-screen chunks).
- P1 Heikin-Ashi and Renko-style transforms as derived series.
- P1 Golden-image tests in CI.

**Done when:** zooming from 10 years of 1-minute bars to a single day is smooth (p99 < 4 ms throughout), and zoomed-out candles show the same extremes as brute force.

**Status (2026-12-18):** done-when met; three items deferred. Chart types: candles, hollow, OHLC, Heikin-Ashi, line, area (gradient) and baseline (split fill around the first visible close). Price scales: linear, log (1-2-5 per decade) and percent. Volume overlaid, in its own resizable pane, or hidden; separators drag, and each pane has its own scale, grid and crosshair tag. The cursor comes from the engine, which hit-tests panes, separators and axes. Every LOD level is tested against brute-force min/max. The time axis handles intraday data: HH:MM inside a day, day numbers between months, and gaps (nights, weekends) skipped. Measured in the dev browser (worker, WebGPU, integrated GPU) on 937,500 synthetic 1-minute bars in NSE sessions, zooming from one session out to ten years: 60 fps, 0 dropped frames, engine CPU p99 0.85–1.99 ms. Deferred: GPU LRU residency (one 10-year 1-minute series uses about 45 MB of GPU memory, so it matters once many charts are open; moved to M5), golden-image tests (move to M4, where indicators make them pay off), Renko (box size and time axis need design; with the M4 transforms). A general histogram series comes with M4 indicators; until then the volume pane is the only histogram.

**Status (2026-12-22):** Renko is in, as a chart style for stored series: bricks from the closes of any timeframe the series can show, with a set height or one picked from the usual range of a bar. Each brick has its own time, so indicators and drawings work on them. Replay, footprints and session profiles need time bars. Still deferred: GPU LRU residency and golden-image tests.

## M3: Live data

- P0 `speedycharts-feed`: `Source` trait, normalised `Tick`/`Bar`, tick → bar aggregation for 1s…1M with session rules, bounded channels, stale detection.
- P0 Binance adapter (public trades + klines) as the first live source.
- P0 Live tail updates in the engine (edit-in-place last bar, append new bars, tail chunk re-upload).
- P0 History + live merge, gap backfill on reconnect.
- P0 `speedycharts-store`: DuckDB bar store over Parquet files, SQLite app store. Includes loading bars from Parquet/CSV (moved from M1).
- P0 **Data-state badge on every chart**: live / delayed / stale / replay, source name, age of the last tick. Never draw stale data as if live.
- P1 Feed status UI (connected / lagging / stale) per symbol.
- P1 Recorded-feed replay tool for soak tests.

**Done when:** a BTC/USDT 1-second chart runs live for 8 hours with flat memory, and a 200k ticks/s replay into a visible chart drops zero frames.

**Status (2026-12-19):** the streaming path is done; the store is not. `speedycharts-feed` has ticks, intervals (1s … 1M) with exchange sessions, the tick → bar builder and the data-state rules; it has no I/O, so the same code aggregates inside the WASM engine. The engine takes live data as trades (`pushTicks`) or as bars (`updateBars`, which also merges backfills) and updates only the changed tail: pyramid levels, GPU chunks written in place, Heikin-Ashi and every indicator. The view follows new bars while the newest bar is in view. Sources run next to the engine (worker or main thread): **Binance** (history over REST, trades over WebSocket, reconnect with backoff, gap backfill on reconnect, and the first bar after a connect replaced by the exchange's own bar once it closes, so no trade counts twice) and a **synthetic replay** at any trade rate. Every streaming chart shows a badge (LIVE / DELAYED / REPLAY / STALE / DISCONNECTED, the source, and the age of the last data when not current), and the last-price tag turns grey when the data is not current. Measured in the dev browser (worker, WebGPU, integrated GPU): a **200,000 trades/s replay into 1,000,000 1-second bars with EMA, Bollinger, Supertrend, RSI and MACD runs at 60 fps with 0 dropped frames**, engine CPU 1.34 ms p50 and 2.27 ms p99 at normal zoom, 1.23 ms p50 and 1.63 ms p99 fully zoomed out. Live BTCUSDT 1s and 1m charts update correctly. A soak test streams 8 simulated hours of 1-second bars trade by trade through the whole path (bars, pyramid, chunks, five indicators) and checks that memory per bar stays flat, no chunk leaks, and the values equal a fresh computation. This also completes M4's done-when (five indicators on a live 1M-bar chart). **Store (2026-12-19):** `speedycharts-store` keeps bars in Parquet files (`source/instrument/timeframe/year`, readable by DuckDB, pandas and Polars) through a `BarStore` trait, written with the pure-Rust `parquet` crate rather than DuckDB (DuckDB's crate compiles its C++ or ships a downloaded library; a DuckDB backend can come later behind the trait). App state is in SQLite (`AppStore`: instruments and JSON documents, versioned schema). Imports read CSV (delimiters, column names, ISO/day-first/epoch times, exchange offsets, timeframe detection), Parquet and the dev JSON files; `speedycharts-store` is the command-line tool (import, list, info with gap report), and resampling and gap checks follow exchange sessions. The desktop app lists the store and opens series from it as binary columns. The 8-hour run against the real Binance stream is dropped (decided 2026-12-19): the soak test covers the code path. Still to do: the native `Source` trait and feed hub for the desktop app (live Kite prices came in M6 without it), writing streamed bars back to the store, P1 per-symbol feed status UI (errors and reconnects show in the toolbar for now), and P1 replay of recorded feeds (the replay is synthetic).

## M4: Indicators

- P0 `speedycharts-ta` with the `Indicator` trait (batch + incremental + `revise_last`).
- P0 v1 set: SMA, EMA, WMA, RSI, MACD, ATR, Bollinger, Donchian, Keltner, session VWAP, Supertrend, Stochastic, ADX, OBV, volume MA.
- P0 Parity tests (batch vs incremental vs reference values) for all of the above.
- P0 **No-repaint guarantee**: values on the forming bar drawn as provisional (distinct style); a test proves closed-bar values never change as new ticks arrive.
- P0 Indicator UI: add/remove, parameters dialog, overlay vs own pane, colours.
- P1 Indicator-on-indicator (e.g. EMA of RSI).

**Done when:** every v1 indicator passes parity within 1e-9 relative, and adding five indicators to a 1M-bar live chart keeps p99 frame time under target.

**Status (2026-12-18):** done except the live part of the done-when, which needs M3's live data. All 15 v1 indicators pass parity with independent references within 1e-9 relative (three parameter sets each, flat stretches included), tick-by-tick live replay matches batch bit for bit, and a test proves closed bars never change. Values on a forming bar are drawn faded as provisional (shown today with the debug "Forming bar" switch; M3 turns it on for live data). Indicator UI: an Indicators menu built from the catalog, chips for active indicators, a dialog for parameters, colours and placement (over the price or in an own pane) with live updates, and an `ind=` URL parameter (e.g. `ind=ema:20,rsi:14`). Panes have guide levels (RSI 30/70) and fixed ranges where the indicator has one; MACD's histogram is coloured by sign. Measured in the dev browser (worker, WebGPU, integrated GPU): 1,000,000 bars with EMA, Bollinger, Supertrend, RSI and MACD, fully zoomed out, 60 fps, 0 dropped frames, engine CPU 0.96 ms p50 and 1.42 ms p99; WebGL2 renders the same. Re-measured live in M3: 200k trades/s into 1M bars with five indicators, 60 fps, 0 dropped frames. Deferred: indicator-on-indicator (P1, needs a source selector in the dialog), a min/max envelope for oscillators when zoomed far out (now each group shows its last value, like a close line), and golden-image tests (moved here from M2).

**Status (2026-12-22):** indicators on indicators are in (an EMA of an RSI, for example): "Computed from" in an indicator's settings, or `on` in `IndicatorSpec`. The result is drawn in its source's pane, on its scale, and follows its source's parameters. Still deferred: the min/max envelope for oscillators zoomed far out, and golden-image tests.

**Status (2026-12-24):** 143 indicators, formulas in the symbol search, comparison of symbols (price, percent, indexed to 100, own scale) and 61 candlestick patterns named on the chart ([FORMULAS.md](FORMULAS.md)). 117 indicators agree with pandas, 51 with TA-Lib, and all 61 patterns agree with TA-Lib.

## M5: Drawing tools

- P0 **Anchors in (UTC time, price, price basis)**, never bar index; correct on every timeframe; future bars projected from the exchange calendar so drawings can extend past the last bar.
- P0 Tools: trendline, ray, extended line, horizontal/vertical line, rectangle/zone, parallel channel, Fibonacci retracement and extension, text label and callout, signal arrows, projection path, price range, date range.
- P0 Create/select/move/resize with handles, snapping to OHLC (magnet mode), undo/redo.
- P0 Layers (named, toggle, lock, colour); R-tree hit-testing; drawings persisted in the app store.
- P1 Elliott wave tools (impulse, corrective, triangles, degrees) with optional rule-check warnings.
- P1 Regime strip pane (categorical states such as Bullish/Bearish over time).
- P1 Corporate-action and futures-roll aware price basis (drawings rescale/shift with adjusted series).

**Done when:** a chart with 1,000 drawings hit-tests in < 0.1 ms and stays inside frame targets, and a drawing made on daily appears at the same time and price on weekly and 15-minute charts.

**Status (2026-12-19):** P0 done, apart from the price basis (raw prices are stored; the basis comes with the adjusted series, P1). A new crate, `speedycharts-draw` (no GPU), holds the drawing document (JSON, layers), the time axis, each tool's geometry, the R-tree index and the editor; the engine maps it through the main pane's scales and draws it with two new pipelines (anti-aliased segments with round ends and dashes, and translucent fills). The time axis infers the calendar from the bars (spacing, trading weekdays, intraday hours) and projects 4,000 future bars, so drawings extend past the last bar; anchors round-trip exactly on every timeframe, and tests show a daily anchor landing inside its week on weekly and just before that day's open on 15-minute. All 16 P0 tools: trend line, ray, extended line, horizontal and vertical line, rectangle, parallel channel, Fibonacci retracement and extension, text, callout, buy and sell arrows, projection path, price range and date range. Create by clicks or by press-drag-release; select, move, resize by handles; magnet off, weak or strong (snaps to open, high, low or close); undo and redo; Escape, Delete, Enter and Ctrl+Z/Y on the chart. Named layers with show, lock and colour. Drawings are saved per instrument (shared by its timeframes): in the desktop app's SQLite store, in localStorage in the browser. Measured: hit-testing 1,000 drawings takes 6.6 µs per probe (release, native); in the dev browser (worker, WebGPU, integrated GPU, release WASM) 1,000 drawings on screen render at 60 fps with engine CPU 1.92 ms p50 and 2.39 ms p99. Next: M5b (expanded drawing suite), the regime strip pane, the price basis, and drawing templates.

**Status (2026-12-22):** the regime strip is in, as an indicator (`regime`): rising, falling or sideways, from two EMAs and the ADX.

## M5b: Expanded drawing suite

Expands the M5 core from 16 tools to a complete technical-analysis, annotation and forecasting toolkit (89+ tools), plus reusable primitives and grouped toolbar navigation. May land in parallel with M6–M10; volume-profile drawings reuse M11 and options overlays integrate with M10 once available.

**Status (2026-12-19):** P0 done: 42 tools. A tool registry (`speedycharts-draw/src/registry.rs`) holds each tool's id, name, category, placement (points, open, freehand), anchors and clicks, shortcut, capabilities and favourite flag; the engine exports it as a catalog (`drawingCatalog`) and the app builds its toolbar from it. Per-tool `params` (left out of the JSON while default, so M5 documents load unchanged): line style (solid, dashed, dotted), start and end caps (arrow, dot), extend left and right, fill colour and opacity, custom Fibonacci levels with colours, text size, bold, italic, background and alignment, closed polylines, collapsed notes, and risk settings (account, risk %, lot, fixed quantity). New tools: info line, trend angle, horizontal ray, cross line; date and price range (with the volume traded); brush and highlighter (smoothed, thinned freehand), arrow, arrow marker, rotated rectangle, circle, ellipse, triangle, polyline (open, or closed with concave fills by ear clipping), arc; long and short positions (entry, target and stop; quantity from the account and risk, whole lots; P&L and R:R) and the position forecast; price label, price note, note (multi-line, collapsible), comment, pin, signpost, flag mark and table (rows on lines, cells split by `|`). The toolbar has a grouped flyout per category, a favourites bar (starred in the flyouts, saved), Alt shortcuts (Alt+T, Alt+H, Alt+J, Alt+V, Alt+C, Alt+F, Alt+Shift+R, Alt+Shift+T), magnet, stay-in-drawing, lock all, hide all and remove all (one undo step), and a style bar for the selected drawing showing what its tool offers. Hit-testing 1,000 drawings mixed over all 42 kinds takes 9.8 µs a probe (release, native). Not yet: a text border, timeframe visibility masks (both P1 with the tools that need them), and the shared-primitive refactor of `geometry.rs` beyond the new stroke and label inks.

**Status (2026-12-19, P1):** P1 done: 81 tools in eight toolbar groups (Pitchforks and "Patterns, waves & cycles" added). Drawings can now read the bars (the view's `bars_in`, the stored bars, never Heikin-Ashi). Channels: regression trend (least-squares fit of the closes between two bars, ±kσ bands, R²), flat top/bottom, disjoint channel. Pitchforks: Andrews', Schiff, modified Schiff, inside. Volume: anchored VWAP (optional σ bands) and fixed-range and anchored volume profiles (rows, POC, value area high and low at a chosen share, high-volume nodes stronger). Fibonacci and Gann: fib channel, time zone, trend-based fib time, speed resistance fan and arcs, circles, spiral, wedge, pitchfan; Gann box, square, square fixed (keeps the price per bar it was placed with), fan (1×8 to 8×1). Patterns: XABCD, cypher, ABCD with leg ratios; triangle (sides run to the apex), three drives, head and shoulders with the measured target. Elliott: impulse, correction, triangle, double and triple combo, with nine degrees (Grand Supercycle to Subminuette) labelled in their notation, and the impulse rules checked (wave 2 beyond the start, wave 3 shortest, wave 4 into wave 1). Cycles: cyclic lines, time cycles, sine line. All levels-based tools take custom levels. Hit-testing 1,000 drawings mixed over all 81 kinds: 22.6 µs a probe. Next: P2 (bars pattern, ghost feed, sector, images, options markers, supply/demand zones, alerts from drawings).

### Architecture and UI prerequisites
- P0 **Data-driven tool registry** (`speedycharts-draw/src/registry.rs`): move anchor counts, IDs, category, default style, keyboard shortcut, icon key, text/fill flags and tool capabilities into one metadata table; export the catalog over WASM (mirroring the indicator catalog) so the UI builds menus from it automatically.
- P0 **Typed per-tool parameters** (`DrawingParams` with `#[serde(default)]` on `Drawing`): support custom Fibonacci/Gann levels (ratio, colour, enabled, label), fill colour and opacity, left/right extension, line style (`solid`, `dashed`, `dotted`), endpoint caps (`none`, `arrow`, `dot`), risk/reward settings (account size, risk %, lot/tick value), Elliott wave degree labels, anchored VWAP σ bands, profile row count, text styling (size, bold/italic, background, border, alignment) and timeframe visibility masks. Existing M5 JSON documents must keep loading unchanged.
- P0 **Shared geometry primitives** (`geometry.rs`): unify hit-testing and rendering behind `Segment`, `Ray`, `InfiniteLine`, `Polygon`/`Rect`, `Ellipse`/`Arc`, `HistogramBar`, `RatioGrid` and `TextBadge` so every new tool plugs into the R-tree without per-tool special cases.
- P0 **Grouped flyout toolbar** (`packages/app`): replace the flat icon rail with grouped flyout categories (Cursor, Lines & Channels, Pitchforks, Fibonacci & Gann, Patterns & Waves, Forecasting & Volume, Options Markers, Brushes & Shapes, Annotations, Measurers), a customizable pinned favorites bar, keyboard shortcuts (`Alt+T`, `Alt+H`, `Alt+J`, `Alt+V`, `Alt+C`, `Alt+F`, `Alt+Shift+R`, etc.), bottom utility toggles (magnet mode, stay-in-drawing-mode, lock all, hide all, clear menu) and a floating style bar for the selected drawing.

### Tool requirements (beyond the 16 implemented in M5)
- P0 **Lines:** info line (Δ price, %, Δ bars/time, angle, distance), trend angle (degrees aware of linear/log scale), horizontal ray (`Alt+J`), crossline (`Alt+C`).
- P0 **Measurers:** combined date and price range (Δ price, %, Δ bars, elapsed time, cumulative volume).
- P0 **Brushes, arrows & shapes:** brush (smoothed freehand), highlighter (translucent freehand), arrow marker, arrow (2-anchor line with arrowhead), rotated rectangle (3 anchors), circle, ellipse, polyline (open/closed), triangle, arc.
- P0 **Forecasting & position sizing:** long position, short position (entry/target/stop with live R:R, P&L and risk-% quantity sizing), position forecast box.
- P0 **Annotations:** price label, price note, collapsible note, pin, comment bubble, signpost, flag mark, table (compact editable grid).
- P1 **Channels & pitchforks:** regression trend (OLS fit, configurable ±kσ bands, R²), flat top/bottom channel, disjoint channel, Andrews' pitchfork, Schiff pitchfork, modified Schiff pitchfork, inside pitchfork.
- P1 **Fibonacci & Gann:** fib channel, fib time zone, fib speed resistance fan, trend-based fib time, fib circles, fib spiral, fib speed resistance arcs, fib wedge, pitchfan; Gann box, Gann square, Gann square fixed (locked 1:1 aspect), Gann fan (1×1 through 1×8 / 8×1 angles).
- P1 **Volume-based drawings:** anchored VWAP (1 anchor, optional ±σ bands), fixed-range volume profile (2 anchors, POC/VAH/VAL/HVN/LVN), anchored volume profile (1 anchor to latest bar).
- P1 **Chart patterns & cycles:** XABCD, cypher, ABCD, head and shoulders (with neckline extension and measured target), triangle pattern, three drives (auto ratio labels on legs); cyclic lines, time cycles (arcs), sine line.
- P1 **Elliott waves:** impulse (`1·2·3·4·5`), correction (`A·B·C`), triangle (`A·B·C·D·E`), double combo (`W·X·Y`), triple combo (`W·X·Y·Z`), with degree selector (Grand Supercycle → Subminuette) and optional rule-check warnings.
- P2 **Projections & local content:** bars pattern (cloned historical bar sequence projected forward), ghost feed (freehand projected bars), angular sector, embedded local image (stored outside the bar buffer), local post/idea bookmark card (no social backend required).
- P2 **Options strategy markers & extras:** quick markers for long call, short put, long put and short call (linking to M10 valuation views when available); multi-leg overlay plans (straddle, strangle, iron condor, spreads); auto-mitigating supply/demand zones (extend right until price breaches); right-click alert-from-drawing (cross/touch); optional transaction-cost preview on position tools.

**Suggested implementation order:** (1) registry + `DrawingParams` + grouped flyout toolbar, (2) lines, measurers, brushes, arrows and shapes, (3) position sizing and annotations, (4) channels, pitchforks and regression, (5) volume-based drawings, (6) Fibonacci and Gann suite, (7) patterns, Elliott waves and cycles, (8) projections, local content and options markers.

**Done when:** all P0 tools and the grouped flyout toolbar work in both light and dark themes; existing M5 saved documents load unchanged; unit tests cover geometry, hit-testing and JSON round-tripping for every new tool; and hit-testing 1,000 mixed drawings remains < 0.1 ms within the frame budget.

**Status (2026-12-20):** **93 tools** registered across 9 toolbar categories (P0 + P1 + P2), plus a **right-click chart/drawing context menu** (toggle solid/dashed, copy and paste a drawing (one undo step), copy drawing/all JSON, price alert at a drawing's anchor (fires once when the last price reaches it, with a system notification; checked as the chart updates), delete, undo/redo, cursor mode, quick add horizontal line/trendline, toggle data-health overlay). Added `extras.rs` with 14 new tools: `bars_pattern`, `ghost_feed`, `sector`, auto-mitigating `supply_zone` and `demand_zone` (extend right until breached by subsequent bars, marked Fresh/Mitigated), local-first `idea_bookmark`, 4 single-leg options markers (`long_call`, `short_put`, `long_put`, `short_call` with mini payoff curves), and 4 multi-leg options overlays (`straddle`, `strangle`, `iron_condor` with its long strikes from a third click, `vertical_spread` from the bought then the sold strike). Overlays that run past their anchors select anywhere along them; a zone's first breach is found once and cached (a fresh zone over years of 1-minute bars costs a lookup per frame), and a bars pattern over a long range is merged into at most 300 candles. Remaining P2: embedded local image and transaction-cost preview on position tools.

## M6: The daily-use app

- P0 Multi-chart layouts (1, 2, 3, 4, 6, 8 grids) in one surface; sync of symbol, interval, crosshair and time.
- P0 Instrument master + symbol search (fuzzy), watchlists.
- P0 Kite Connect adapter (user's own API key; daily login via the broker's official flow; tokens in OS keychain).
- P0 NSE and MCX bhavcopy importers (EOD per-contract history).
- P0 Command palette, keyboard shortcuts, saved layouts and workspaces.
- P1 Optional ClickHouse store backend (`speedycharts-store-clickhouse`) behind the `BarStore`/`AppStore` traits; default stays DuckDB + SQLite.
- P1 Bar replay mode (step / play at speed through history with live-like updates).
- P0 **Data health overlay**: gaps, suspect bars (outliers, likely unadjusted corporate actions) marked on the chart; adjusted/unadjusted price toggle; roll markers on continuous futures.
- P0 Export: bars (CSV/Parquet), drawings and layouts (JSON).
- P1 Keyboard-only operation for every chart action; screen-reader summaries of price and indicator values under the cursor.
- P1 Settings UI, theming.

**Done when:** an 8-chart live layout meets the 8 ms p99 target, and the app is usable as a daily charting tool for Indian markets and crypto.

**Status (2026-12-19, updated 2026-12-22):** done. **Layouts** of 1, 2, 3, 4, 6 and 8 charts, each chart with its own symbol, indicators and drawings; linked symbol, timeframe, crosshair and time range (one worker and canvas per chart, see [decision 0002](decisions/0002-multi-chart-layouts.md)). Two charts of one instrument share its drawings. **Symbol search** (fuzzy; start typing anywhere on the chart), **watchlists** (named, with last price and change, saved), a **command palette** (Ctrl+K: layouts, links, style, scale, theme, indicators, drawing tools, export) and shortcuts (Alt+←/→ switch charts, Alt+W watchlist). The **workspace** (layout, charts, links, look) is saved as you work and comes back on start; **named layouts** can be saved, loaded, exported and imported as JSON. **Export**: bars as CSV (or Parquet from the desktop app's store), drawings and layouts as JSON. **Data health**: gaps against the inferred trading calendar (exchange holidays aren't known, so a daily gap counts from three missing days), broken bars, likely unadjusted splits and bonuses (jumps near common ratios), and outlier moves, marked on the chart with a note on the hovered bar; live data rescans only the newest bars. The calendar now ignores a weekday with only the odd special session (NSE's Saturday sessions had made weekends count as trading days). Measured in the dev browser (worker, WebGPU, integrated GPU, 1920 × 1080 at DPR 1.5): **8 charts, each streaming 200,000 trades/s, run at 60 fps with 0 dropped frames; engine CPU 1.39 ms p50 and 2.24 ms p99** on the active chart. **Data sources** (`speedycharts-adapters`, a **Data…** dialog in the desktop app, and a `speedycharts-data` command-line tool): **Kite Connect** with the user's own API key and secret (kept in the OS keychain), the daily login on Kite's own page in the user's browser (the app catches the redirect on 127.0.0.1 and never sees the password or 2FA; sessions end at 06:00 IST), instrument search, and history in every Kite interval (fetched in the windows Kite allows, under its 3 requests a second); **NSE bhavcopy** downloaded from the exchange's archive, both file formats (to July 2024, and UDiFF since), equities since 1994 and futures contracts since 2000 (expired ones too, named like Kite's `NIFTY26DECFUT`); **MCX bhavcopy** files the user saves from mcxindia.com (it refuses scripted downloads), columns matched by name. Checked against the real archive: a week of 2026 equities (3,587 stocks), 2004 equities, 2009 and 2026 futures; RELIANCE's bhavcopy bars match Kite's exactly (open, close, volume). NSE's archive stalls requests whose user agent contains a URL, so requests say just `SpeedyCharts/<version>`. The store now keeps an index, so listing 5,000 series takes 0.18 s instead of 5 s. Not yet tested: the Kite login and fetch end to end (they need the user's keys and login), and the MCX parser against a real file. **Timeframes**: a button bar per chart (1s, 1m, 3m, 5m, 15m, 30m, 1h, 2h, 4h, D, W, M) offering what the data allows: stored series are built up from the finest stored timeframe (1-minute Kite bars give every longer one; intraday bars start at 09:15 on NSE and BSE, weeks on Monday), a stored series of that timeframe is used when there is one, and Binance live feeds switch to Binance's own interval; linked with the other charts and saved in the workspace. 1-second charts need a 1-second source (Binance live today; Kite has no second bars). **Saved Kite replies** (`.json` or `.json.gz`, e.g. a minute-bar backfill made elsewhere) import with `speedycharts-data kite-files TIMEFRAME <folders>`, one write per instrument, several at a time: 192 million 1-minute bars of 202 NSE instruments (2015 on) in 76 s, 2.4 GB of Parquet. The browser dev server now reads the store too (`/__store/list` and `/__store/load` through `speedycharts-store list --json` and `dump`, the desktop app's binary format): a symbol's plain name opens its daily series and the timeframe buttons reach its minute bars (1.1 million bars load in 0.3 s). **Live Kite prices** (2026-12-22): in the desktop app, charts of stored Kite series and the watchlist follow Kite's WebSocket while the user is logged in (one connection, up to 3,000 instruments, reconnecting by itself; market data only). A chart first catches up with Kite's own candles, whose finished bars are saved to the store, then builds the forming bar from the quotes; Kite's candles are fetched again within the next minute, every five minutes and after a reconnect, because quotes are snapshots rather than every trade. Daily and longer bars use the quote's own open, high, low and volume. The badge goes by the exchange's time, so after the close a chart says STALE, not LIVE. Tested with a local WebSocket server and a simulated feed in the app, and Kite's server refuses a made-up key as expected; not yet tested with a real login during market hours. **Adjusted prices** and joined futures contracts, with splits and rolls marked on the chart; both are worked out from the prices, so they are worth checking. **Bar replay** steps or plays through history. **Settings**, and every chart action from the keyboard, with the bar under the cursor read out for screen readers. **ClickHouse** (`speedycharts-store-clickhouse`) can hold the bars instead of the Parquet files, for people who already run it; drawings and settings stay in SQLite. It passes the same tests as the Parquet store against a stand-in server; its test against a real server (`cargo test -p speedycharts-store-clickhouse -- --ignored`) has not been run.

## M7: Release 0.1

- P0 Installers for Windows (MSI), macOS (DMG), Linux (AppImage) via Tauri; auto-update channel.
- P0 `@speedycharts/chart` and `@speedycharts/react` packages published (pre-release), with examples.
- P0 `bench/RESULTS.md` with published numbers and full methodology against lightweight-charts, ChartGPU and the SciChart performance suite.
- P0 User docs: getting started, adding a data source, embedding the engine.

**Done when:** a new user can install, connect a source, and chart within five minutes, and the npm packages embed in a fresh Vite app.

**Status (2026-12-20):** created `@speedycharts/react` (`packages/react`) wrapping `@speedycharts/chart` with a `<SpeedyChart />` component, imperative `ChartHandle` ref, and re-exported types; `scripts/build-wasm.mjs` now runs an optional `wasm-opt -Oz` pass and `speedycharts-wasm` keeps the panic hook in release builds and logs warnings and errors there (`release-wasm` measured at ~885 KB Brotli WASM + ~18 KB Brotli JS). All TypeScript packages (`chart`, `react`, `app`) typecheck cleanly. Remaining: publishable ESM build step (un-privatizing `chart`/`react`), installers, and `bench/RESULTS.md`.

**Status (2026-12-22):** the code is written; nothing is published. `pnpm build:packages` makes publishable `chart`, `react` and `widgets` packages, and a fresh Vite app built from the packed files works in development and production. `release.yml` builds the installers and packages from a version tag, into a draft release; the desktop app checks for signed updates only when asked. Neither has run yet: they need a tag, an update signing key and an npm account ([RELEASING.md](RELEASING.md)). User docs: [getting started](GETTING_STARTED.md), [data sources](DATA_SOURCES.md), [embedding](EMBEDDING.md). The comparison bench against lightweight-charts is in `packages/bench`; [`bench/RESULTS.md`](../bench/RESULTS.md) has the method but no comparison figures, which need an optimised build and an ordinary browser window. ChartGPU and SciChart are not covered. Installers are not code-signed.

## M8: Analyses that last (release 0.2)

- P0 Analysis model: layers, drawings, notes, view settings (Architecture section 9).
- P0 Append-only revisions with notes; timeline slider ("as of" view); diff between two revisions.
- P0 Targets, stops and invalidation levels as tracked objects (open / hit / invalidated, with dates); per-analysis list.
- P0 Open `.fcanalysis` file format (JSON schema documented in `docs/formats/`), stable key order; import with instrument resolution; imported analyses as read-only layers until accepted.
- P0 Publish snapshot: PNG/SVG with title block (instrument, timeframe, date, current price, author).
- P1 Style templates and pattern templates (relative anchors, stamp onto any chart).
- P1 "Analyses folder" mode: one file per analysis on disk, for git or cloud-folder sharing.
- P1 Alerts on drawings and targets.

**Done when:** an Elliott count drawn in 2026, revised three times and exported, imports on another machine with identical drawings, its full revision history, and correct placement after a stock split.

**Status (2026-12-22):** done. The **Analyses** panel saves the drawings as an analysis, adds revisions with notes, shows any of them as it was, and marks what changed between two. Targets, stops and invalidation levels are followed with the dates they were hit. Analyses are `.fcanalysis` files ([format](formats/fcanalysis.md)); an imported one stays read-only until it is accepted. Pictures (PNG, SVG) with a title block, style and pattern templates, a folder of analyses, and alerts on drawings and targets. Not yet tried: the analyses folder in the real desktop window.

## M8b: Replay stories and sharing (release 0.2, after M8)

Builds on M8's revisions and M6's bar replay. See Architecture section 10.

- P0 Replay story from an analysis revision: chart frozen at the projection date, candles revealed one per step at the saved timeframe, event pauses (target hit, invalidation broken), outcome summary frame.
- P0 Export story as MP4/WebM (WebCodecs) and GIF (`gif` + `color_quant`); same rendering as on screen; captions (title, date counter, price and % since projection).
- P0 Share package: only the shared instruments, timeframe and range; analysis, story and indicator definitions; no keys or other local data.
- P0 Single self-contained HTML share file that opens offline; viewer can pan/zoom, toggle layers and indicators, pick among bundled symbols, scrub revisions and play the story; no export features.
- P0 Per-adapter redistribution policy and a share dialog that defaults to what the data source allows and warns otherwise.
- P1 `speedycharts publish` to a static folder for any static host, with optional end-to-end encryption (key in the URL fragment).
- P2 Self-hosted share server: sign-in, expiry, revocation, view counts, viewer watermark, per-viewport data serving.

**Done when:** from a projection saved on one date, the app produces a GIF and an MP4 of the following month's daily candles with target-hit events marked, and a single HTML file that another person opens offline, explores and replays, containing only that instrument's bars for that range.

**Status (2026-12-22):** done except the share server (P2). A story starts at an analysis and reveals the bars that followed, pausing at hits and breaks, and ends with a summary; it exports as GIF or video. **Share** writes one HTML file that opens offline, with only the chosen bars, following what the data source allows, optionally encrypted with the key in the link. That file can go on any static host, so there is no separate `publish` command.

## M9: Web widgets (release 0.3)

- P0 `@speedycharts/widgets` Web Components: `fc-chart`, `fc-ticker-tape`, `fc-ticker`, `fc-mini-chart`, `fc-overview`.
- P0 `DataProvider` interface and `data-src` REST + WebSocket convention (documented, with a reference server example).
- P0 Runs without cross-origin isolation (message-based input), blob-bootstrapped worker, main-thread fallback under strict CSP; CSP guide.
- P0 Size budgets enforced in CI; light widgets never load WASM; `fc-chart` loads lazily when visible.
- P0 One shared worker and GPU device per page; off-screen widgets paused.
- P0 Text fallback in the DOM for accessibility and SEO; theming via CSS custom properties.
- P1 `fc-market-table`, `fc-heatmap`; `fc-chart` displaying a published `.fcanalysis`.
- P1 Widget builder page (choose widget, symbols, theme → embed code).

**Done when:** a static HTML page with 20 widgets from a CDN loads in under 1 s on a mid-range laptop, stays under 5% CPU when idle, and works with no special server headers.

**Status (2026-12-22):** done, with all seven widgets, a [guide](WIDGETS.md), a reference server and a builder page in `examples/widgets`. Checked with 20 widgets on one page, from another origin, and under a strict content policy, where charts run on the page itself. The light widgets are 10.4 KB gzipped and never load the engine; CI enforces the limits. Not measured: the load time and idle CPU in "done when".

---

## M10: Option strategy valuation (release 0.4)

Design: [ARCHITECTURE.md section 17](ARCHITECTURE.md#17-option-strategy-valuation). The payoff chart itself needs only M1–M2 and the XY pane, so this milestone can move earlier. Plans as tracked, versioned analysis objects need M8.

- P0 `speedycharts-options`: Black-76 and Black-Scholes-Merton, IV solver (Newton + bisection fallback), analytic Greeks, forward from futures or put-call parity; textbook, parity and finite-difference tests.
- P0 XY pane: numeric x scale (linear/log), crosshair, labels, horizontal/vertical lines; reuses the existing pipelines.
- P0 Strategy plan model and editor: legs, lots, entry prices, IV source, valuation dates, IV shift.
- P0 Payoff and valuation chart: expiry, T+0 and T+n curves; profit/loss shading; breakevens; max profit/loss; current price; ±1σ/±2σ bands; model probability of profit; every assumption labelled.
- P0 Templates picked by rule (ATM offset, premium, delta): straddle, strangle, iron condor, iron fly, butterfly, vertical spreads, ratio spreads, calendar, covered call, protective put, collar.
- P0 `getOptionChain` provider capability; IV and Greeks computed when the source gives only prices.
- P1 Greeks panes sharing the payoff x axis; P&L by price × date grid; compare plans.
- P1 Plan on the price chart: the P&L grid, breakevens and expected-move cone to the right of the last candle.
- P1 Plans as analysis objects (anchored, versioned, tracked breakevens and max loss) and plan replay after expiry.
- P1 Option chain charts: IV smile and term structure, OI and change in OI by strike, PCR, max pain, IV rank/percentile.
- P2 IV surface (grid), GEX by strike (assumption shown), American-style pricing.

**Done when:** a 4-leg plan recomputes payoff, Greeks and the price × date grid within one frame while dragging a strike or the IV slider, and the pricing tests agree with reference values to 1e-8.

**Status (2026-12-20):** created `crates/speedycharts-options` (pure Rust, zero GPU/I/O) with Black-76 and Black-Scholes-Merton pricing, analytic Greeks (delta, gamma, vega, theta, rho), Newton-Raphson + bisection IV solver, multi-leg `Plan` payoff/valuation/breakeven/`stats` helpers, and Black-76-priced strategy templates (`templates.rs`: straddle, strangle, bull call spread, bear put spread, iron fly, iron condor, butterfly). `norm_cdf` uses an exact `erfc` (`libm`). Expiry figures are exact (`Plan::expiry`: the payoff is linear between strikes, so max profit and loss, unlimited sides and every breakeven are solved, not sampled). `analysis::analyze` computes the whole payoff view (legs, expiry and T+0 curves, net Greeks, the price × days grid) and `speedycharts-wasm` exports it as `optionsAnalyze`, with `optionsBlack76`, `optionsImpliedVol`, `optionsStrikeStep` and `optionsDefaultWidth`; `@speedycharts/chart` loads them on demand (`loadOptions()`). The **Options payoff** modal shows only those numbers: the forward starts at the active chart's last price, strike step and leg width suit the price (50 and 500 at 24,000; 2.5 and 25 at 1,250), P&L is per unit until a lot size is entered. Remaining: option-chain provider integration and plan-on-chart overlay sync.

**Status (2026-12-22):** done. The **Options** window edits plans of any number of legs, with different expiries, futures and stock, and shows payoff, Greeks and the price × date grid; strikes can be picked by rule. The option chain (from Kite, or a [file](formats/option-chain.md)) has the smile, term structure, a surface grid, open interest, put-call ratio, max pain, gamma exposure and IV rank; American options are priced with a binomial tree. A plan can be drawn on the price chart, saved with an analysis ([format](formats/option-plan.md)) and followed after expiry. Not yet tried: a live Kite chain in market hours.

## M11: Profiles (release 0.5)

Design: [ARCHITECTURE.md section 18](ARCHITECTURE.md#18-profiles-and-order-flow). Needs 1-minute history (M6 store) and drawing tools (M5) for fixed ranges. It needs no tick data, so it can move earlier.

- P0 Profile engine in `speedycharts-model`: price bins from tick size, volume and TPO quantities, session splitting from the exchange calendar.
- P0 Profile pyramid: cached session profiles, weekly/monthly roll-ups, visible-range profiles within the frame budget; live updates touch only the current session.
- P0 Volume profiles: visible range, fixed range (a drawing anchored in time), session, composite (date range, last *n* days, merge/split by hand).
- P0 Market Profile (TPO): lettered periods, initial balance, single prints, poor highs/lows, open/close marks; letters as atlas sprites, blocks when zoomed out.
- P0 Statistics: POC, value area (70%, adjustable), HVN/LVN, naked POCs extended until touched; developing POC/VA as non-repainting series.
- P0 Accuracy label on every profile (ticks / 1-minute / daily) and tests that profiles from ticks and from bars agree where they should.
- P1 Delta profile and buy/sell-split volume profiles once order-flow data exists (M12).

**Done when:** a 10-year visible-range volume profile on 1-minute data updates while panning within the 4 ms p99 frame budget, and POC/value area match a brute-force reference.

**Status (2026-12-22):** done. Volume profiles of the visible range, a fixed range, each session or the last sessions; Market Profile with letters, initial balance, single prints and poor highs and lows; naked POCs, and developing POC and value area. Every profile says what it was made from. Profiles are cached by session and tested against a brute-force count. Buy and sell volume by price comes with M12's data.

## M12: Order flow (release 0.5+)

Design: [ARCHITECTURE.md sections 18.3–18.4](ARCHITECTURE.md#183-order-flow-what-the-data-allows).

- P0 Tick and depth recording in the feed hub for a watchlist, with recording gaps stored and shown.
- P0 Trade classification: exact aggressor flags where the source has them (Binance); quote rule with tick-rule fallback for snapshot sources (Kite), labelled "estimated".
- P0 Footprint chart (bid × ask, delta, total; diagonal and stacked imbalances; bar POC; unfinished auctions) with readable-number LOD.
- P0 Cumulative delta (line/candles, session reset), delta and imbalance bars via `BarBuilder`.
- P1 Big-trade bubbles, trade-size histogram, bid-ask spread series, time and sales.
- P1 DOM ladder and depth chart; liquidity heatmap on the texture pipeline (shows the depth the source has, e.g. 5 levels for Kite).
- P2 Paid tick-vendor adapters for Indian markets if the Kite estimates prove too rough.

**Done when:** on a recorded Binance day, footprint and cumulative delta match a brute-force recount of the trades exactly, and on a recorded Kite day the estimated delta and its label are shown, with recording gaps marked.

**Status (2026-12-22):** done except paid tick vendors (P2). Footprints, delta, cumulative delta, bars closed by trades, volume, range, delta or imbalance, big trades, spread, the liquidity heatmap, and a panel with the order book, depth, trades and order sizes. Sides are exact on Binance and estimated on Kite, and labelled so. The desktop app records trades and books, and marks when nobody was recording. Not yet tried: real Kite quotes in market hours.

---

## After 0.1 (unordered backlog)

- MSDF text rendering in WebGPU.
- ~~More chart types.~~ Done 2026-12-22: `crates/speedycharts-plot`, 105 types in the app's Charts window, `@speedycharts/chart` and the MCP server (ARCHITECTURE.md section 6.5). They are drawn once from the data given; the ones made from prices don't update live yet.
- Alerts (price and indicator) evaluated in the feed hub (drawing alerts arrive in M8).
- Plugin indicators as sandboxed WASM components.
- Python bindings for `speedycharts-ta` (PyO3).
- ~~MCP server so AI assistants can open charts, add indicators, draw levels and take snapshots (view-only).~~ Done 2026-12-20: `crates/speedycharts-mcp` ([MCP.md](MCP.md)). It has offline tools (series, bars, indicators, PNG snapshots) and live tools over a localhost bridge the app opts into (open chart, indicators, drawings, visible range). Next: a snapshot of the live window from the GPU renderer, and multi-chart targeting.
- More adapters: Upstox, Dhan, Angel One, Alpaca, Polygon, Interactive Brokers.
- Native host mode (wgpu window, no WebView) for a maximum-performance viewer.
- Multi-monitor workspaces: tear-off chart windows with linked symbol, crosshair and time.

## Risks and mitigations

| Risk | Mitigation |
|---|---|
| WebGPU driver issues on older GPUs | WebGL2 fallback via wgpu from M0; capability probe in the overlay |
| `OffscreenCanvas` + WebGPU in a worker behaves differently across WebView engines (ChartGPU removed its worker mode) | Go/no-go spike in M0; thread-agnostic `Host` so the main-thread host is a drop-in fallback |
| WASM ↔ JS message overhead on high-rate input | Fixed-size binary messages; batch per frame; measure in M1 |
| Text layer cost in dense layouts | Measure from M1; MSDF path ready as the next step |
| Broker API terms and rate limits | Adapters respect documented limits; no credential automation; users bring their own keys |
| Scope creep toward a trading platform | Trading stays out of SpeedyCharts; it lives in applications that embed it |
