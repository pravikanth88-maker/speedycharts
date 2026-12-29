# SpeedyCharts architecture

Status: the design SpeedyCharts was built from (December 2026), kept for its reasons. It is released (0.1 on 2026-12-28). For the code as it is, and where it differs from this plan, read the [technical report](TECHNICAL_REPORT.md).

## 1. Goals

SpeedyCharts is a financial charting engine and desktop app, built to be:

1. **Fast:** pan and zoom over millions of bars at the display's refresh rate, with live ticks, on mid-range hardware.
2. **Smooth:** no dropped frames caused by UI work, garbage collection, data loading or indicator math.
3. **Friendly:** a modern UI (layouts, drawing tools, indicators, watchlists, command palette) that is pleasant for daily use.
4. **Multi-source:** any market data source plugs in through one adapter interface (broker APIs, exchange files, crypto exchanges, CSV/Parquet).
5. **Embeddable:** the engine is a library first. The desktop app is one consumer; other applications (for example a backtesting or analytics suite) embed the same engine.
6. **Beyond candles:** the chart types traders use (derived bars, profiles, comparisons, statistics), and option strategy valuation: payoff, Greeks and P&L across price and time (sections 6.5, 17 and 18).

### Non-goals (for now)

- Order entry and trading. SpeedyCharts displays data; trading belongs to applications that embed it.
- A scripting language like Pine. Indicators are Rust (built-in) at first; a plugin story comes later (see roadmap).
- Mobile apps.
- A hosted cloud service run by the project. Sharing works through files and hosting the user controls (section 10).
- Order-book heatmaps (Bookmap-style). The architecture leaves room for them (see 14), but they are not in the first releases.

## 2. Principles

1. **The render loop never shares a thread with UI framework code.** React lives on the main thread; the engine lives in a worker.
2. **Data moves as binary columns, never as JSON**, on any path that runs per frame or per tick.
3. **Upload once, move the camera.** Panning and zooming change a small uniform buffer, not vertex data.
4. **Never draw more than about two primitives per pixel column.** Zoomed-out views use a level-of-detail pyramid.
5. **Measure everything.** Every performance claim has a benchmark in `bench/` and a number in CI.
6. **f64 on the CPU, f32 on the GPU, and never let f32 see large absolute values.**
7. **One indicator implementation.** The same Rust code computes the full history (batch) and updates live (incremental), and tests prove they agree.
8. **No repainting.** Values on the forming bar are marked provisional; once a bar closes, its indicator values never change.
9. **Show the data's truth.** Every chart shows whether its data is live, delayed, stale or replayed, and marks gaps and suspect bars. Never silently draw old or bad data.
10. **No artificial limits.** No caps on charts, indicators, drawings, alerts or layouts.

See [RESEARCH.md](RESEARCH.md) for the user problems and competing projects behind principles 8–10.

## 3. System overview

```
┌──────────────────────────── Desktop app (Tauri 2, WebView2 / WKWebView) ─────────────────────────────┐
│                                                                                                      │
│  MAIN THREAD  ── React 19 + TypeScript                                                               │
│    app shell · layout manager · toolbars · watchlist · symbol search · indicator dialogs ·           │
│    drawing properties · settings · command palette                                                   │
│         │ commands (setSymbol, addIndicator, setTool, …)       ▲ events (selection, hover, viewport)  │
│         ▼  postMessage, low rate                               │  throttled (≤ 30 Hz)                 │
│  CHART WORKER  ── Rust → WASM (wasm-bindgen) + OffscreenCanvas                                       │
│    engine: layout of panes · scales · input → camera · crosshair · drawings · hit-test · replay       │
│    renderer: wgpu on WebGPU (WebGL2 fallback) · 2D text layer                                        │
│    series store: chunked SoA columns + LOD pyramid · incremental indicators (speedycharts-ta)           │
│         ▲ binary batches (ArrayBuffer transfer / SharedArrayBuffer ring)                              │
├─────────┼────────────────────────────────────────────────────────────────────────────────────────────┤
│  NATIVE SIDE  ── Rust (Tauri core, tokio)                                                            │
│    feed hub: source adapters · normaliser · tick → bar aggregation · subscription fan-out            │
│    local store: DuckDB (bars, over Parquet) · SQLite (instruments, layouts, drawings, settings)      │
└──────────────────────────────────────────────────────────────────────────────────────────────────────┘

Browser build: the same main thread + worker. Sources that a browser can reach directly (public
exchange streams such as Binance) run in the chart's worker; brokers and files go through the
feed hub, a separate local process reached over WebSocket (binary frames). Nothing else changes.
```

### Why a worker + WASM + WebGPU, inside Tauri

| Alternative | Why not (as the main path) |
|---|---|
| Canvas 2D in TypeScript (TradingView / lightweight-charts style) | Proven and good, but CPU-bound redraw of every visible primitive every frame. It caps out earlier with many charts and live data. Kept as the text layer and as a fallback renderer later if needed. |
| Native wgpu window + WebView overlay for UI | Compositing a WebView over a native GPU surface (menus over the chart, popups, transparency, DPI changes, multiple windows) is a long tail of OS-specific bugs. |
| Pure Rust UI (egui / iced / Slint) | Fast, but building a polished, accessible, themeable trading UI (dialogs, tables, text inputs, IME) is far slower than with web tech. |
| Electron | Works, but Tauri gives a native Rust process for the feed hub, a smaller footprint, and the same WebView engines. |

The worker boundary is the key decision: React re-renders, layout and JS GC pauses on the main thread **cannot** delay a chart frame, because the chart does not run there.

The renderer is written against `wgpu`, so the same crate can later drive a native window (for a "maximum performance" mode or a non-web host) without a rewrite.

### Thread-agnostic engine (insurance)

ChartGPU shipped a worker mode and later removed it (reason undocumented), so the worker path is treated as a bet to verify, not an assumption. The engine never touches the browser directly; it talks to a `Host` interface:

```rust
pub trait Host {
    fn surface(&self) -> SurfaceTarget;          // OffscreenCanvas (worker) or HtmlCanvas (main thread) or native window
    fn now(&self) -> f64;                        // frame clock
    fn request_frame(&self);                     // rAF in either context
    fn input(&self) -> &InputState;              // read from the shared control block or direct events
    fn emit(&self, event: EngineEvent);          // to the UI, throttled
}
```

Two hosts are kept working from M0: **WorkerHost** (default) and **MainThreadHost** (fallback). Switching is a startup option, so a WebView limitation found later costs a configuration change, not a redesign.

As built in M0, the boundary sits one level higher than the sketch above. Each host is TypeScript (`packages/chart`): it owns the frame clock (`requestAnimationFrame`), reads input from the control block, and calls a passive engine through wasm-bindgen (`setInput`, `frame(now)`). The only host-specific Rust is which canvas type creates the surface. The Rust `Host` trait comes in only when a native-window host needs it. See [decisions/0001-render-host.md](decisions/0001-render-host.md).

### Input path: shared control block

Pointer position, buttons, wheel delta, modifier keys and canvas size/DPR are written by the main thread into a small `SharedArrayBuffer` control block (a fixed layout of a few dozen bytes, with a sequence counter). The worker reads it at the start of each frame. Discrete events (click, key press, drag end) still go as messages so none are lost. This avoids one `postMessage` per mouse move and keeps input-to-photon at one frame. Mochart uses the same technique. SharedArrayBuffer needs cross-origin isolation (COOP/COEP), which the Tauri custom protocol sets; without it, the host falls back to per-frame coalesced messages.

## 4. Repository layout

```
speedycharts/
  crates/
    speedycharts-model/    time & price math, scales, series store, chunking, LOD pyramid  (no GPU, no I/O)
    speedycharts-ta/       technical indicators: batch + incremental, same code             (no GPU, no I/O)
    speedycharts-screen/   the screener: stored series that meet a condition               (native, no GPU)
    speedycharts-options/  option pricing (Black-76, BSM), implied vol, Greeks, strategy plans  (no GPU, no I/O)
    speedycharts-plot/     105 non-live chart types: a JSON description in, shapes and text out  (no GPU, no I/O)
    speedycharts-render/   wgpu pipelines, WGSL shaders, text layer, frame graph
    speedycharts-draw/     drawing tools: tool registry, anchors, time axis, tool geometry, R-tree hit-test, editor  (no GPU, no I/O)
    speedycharts-engine/   panes, layouts, input, camera, crosshair, drawings, hit-test, replay, sync
    speedycharts-wasm/     wasm-bindgen API for the worker; message protocol
    speedycharts-plot-wasm/  the same chart types for the browser, as a separate download
    speedycharts-feed/     source adapter trait, normaliser, bar aggregation, subscriptions (native)
    speedycharts-store/    Parquet bar store, SQLite app store, CSV/Parquet import (native)
    speedycharts-store-clickhouse/  optional: the same bar store in a ClickHouse server (native)
    speedycharts-mcp/      MCP server for AI assistants, view-only (native)
    speedycharts-adapters/ one module per source: csv, parquet, binance, kite, nse-bhavcopy, mcx-bhavcopy, …
  apps/
    desktop/            Tauri 2 app (Rust side wires feed + store; web side is packages/app)
    feedd/              standalone feed hub process for the browser build
  packages/
    protocol/           TypeScript types + codecs for worker and feed messages (generated from Rust)
    chart/              @speedycharts/chart: framework-free TS wrapper that owns the worker
    react/              @speedycharts/react: React bindings (<Chart/>, <ChartLayout/>, hooks)
    widgets/            @speedycharts/widgets: Web Components (fc-chart, fc-ticker-tape, fc-mini-chart, …)
    app/                the desktop/web app UI (React)
  bench/                benchmark harness, datasets, baseline comparisons
  examples/             minimal embeds (vanilla TS, React)
  docs/
```

Dependency rule: `model`, `ta` and `options` depend on nothing GPU- or I/O-related, so they compile anywhere (WASM, native, Python bindings later). `render` depends on `model`; `engine` on `model`, `render`, `ta`, `options`; `wasm` on `engine`. Native-only crates (`feed`, `store`, `adapters`) never enter the WASM build.

## 5. Data model

### 5.1 Instruments and time

- `InstrumentId`: a stable internal u64, mapped to source-specific symbols/tokens in the instrument master.
- Timestamps: `i64` nanoseconds since the Unix epoch, UTC. Exchange time zones and sessions come from a calendar per exchange (trading days, holidays, session open/close, special sessions such as Muhurat trading).
- Prices: `f64` on the CPU. Each instrument has a tick size; prices are validated against it at ingest.

### 5.2 The x axis is the bar index

The horizontal axis is **logical**: bar 0, 1, 2, … The time of each bar is a lookup. This removes nights, weekends and holidays without special cases, keeps candle spacing uniform, and gives the GPU small integers to work with. Time-based features (session breaks, date labels, aligning multiple symbols) use the per-bar time column.

For multi-symbol layouts with synced time, each chart maps a shared *time cursor* to its own bar index by binary search.

### 5.3 Series storage

```
Series
 ├─ meta: instrument, timeframe, price scale, tick size
 ├─ chunks: Vec<Chunk>              (fixed capacity, default 65,536 bars)
 │    ├─ time:   [i64]
 │    ├─ open/high/low/close: [f64]
 │    ├─ volume: [f64]
 │    ├─ price_origin: f64          (chunk base price for GPU upload)
 │    ├─ gpu: Option<GpuChunk>      (buffers + upload generation)
 │    └─ lod: [LodLevel]            (see 5.4)
 └─ tail: mutable last bar          (live updates edit in place)
```

- Columns are struct-of-arrays, so the GPU upload, LOD build and indicators all stream through contiguous memory.
- Chunks are immutable once full, so their GPU buffers and LOD levels never change.
- Only the tail chunk and the live bar are re-uploaded on ticks (a few bytes per tick).
- Older chunks can be evicted from GPU memory and re-uploaded on demand (LRU), so history length is bounded by RAM, not VRAM.

### 5.4 Level-of-detail pyramid

For each chunk, levels at factors 4, 16, 64, 256, 1024. Each level stores per bucket: `first open`, `max high`, `min low`, `last close`, `sum volume`, plus the first bar index.

The renderer chooses the finest level whose buckets are at least about 0.5 px wide on screen, so the number of drawn primitives stays around one to two per pixel column at any zoom. Zoomed-out candles therefore show true extremes (no missing spikes), which naive decimation gets wrong.

Line and area series use the same min/max buckets (drawn as vertical spans + connecting segments), which is equivalent to M4 downsampling and preserves the visual shape exactly. LTTB-style sampling is deliberately not used: it picks representative points and can drop the very highs and lows a trader is looking for.

The LOD build is CPU-side and incremental (appending bars updates only the last bucket per level). A compute-shader build is an optimisation to try only if profiling shows the CPU build matters.

### 5.5 GPU precision

f32 has a 24-bit mantissa (about 7 decimal digits). Two traps and their fixes:

- **Time:** never sent to the GPU. x is the bar index relative to the chunk start, a small integer.
- **Price:** each chunk stores `price - price_origin` as f32. The uniform buffer carries `(price_origin - view_price_center) * scale` computed in f64 on the CPU. So the shader only ever handles small relative values, and a zoomed-in view of a 5-digit price shows no jitter.

### 5.6 Derived bars: charts that are not built on time

Renko, range, tick, volume, Kagi, three-line break and point & figure all fit the bar-index model: each brick, column or line is one index. They are produced by a **bar builder** in `speedycharts-model`:

```rust
pub trait BarBuilder {
    type Params: Serialize + DeserializeOwned;
    fn new(params: Self::Params) -> Self;
    fn push_trade(&mut self, t: &Trade, out: &mut Vec<DerivedBar>);   // exact, from ticks
    fn push_bar(&mut self, b: &Bar, out: &mut Vec<DerivedBar>);       // approximate, from finer bars
    fn provisional(&self) -> Option<DerivedBar>;                       // the forming brick/column
}
```

- Every derived bar keeps its **open and close time**, so drawings (anchored to time + price, section 9.1) and synced crosshairs still work across a candle chart and a Renko chart of the same symbol.
- **Built from ticks, the result is exact. Built from bars, it is an approximation**, because the path inside a bar is unknown (did the high or the low come first?). The chart says which one it is ("Renko 10 pts · from 1-minute bars"), following principle 9. Builders from bars use the conventional O→H→L→C or O→L→H→C ordering by bar direction, and tests pin that rule.
- Like indicators, builders run batch over history and incrementally on live data, with parity tests. The forming brick is provisional (principle 8): it never appears as a finished brick until its threshold is crossed.
- Box sizes can be fixed or ATR-based. An ATR-based size is computed once at a chosen date and then frozen, so history does not redraw when new data arrives.
- Equivolume and volume-width candles break the "uniform bar width" rule. They add a per-bar x-offset column (prefix sum of widths). The camera still maps index → x, through that column, so panning and LOD work unchanged.

## 6. Rendering

### 6.1 Surface and frame structure

- One `OffscreenCanvas` per **window**, transferred to the worker. All panes of all charts in that window render into it using viewports and scissor rects. This avoids per-pane GPU contexts and the browser's context limit. *(As built in M6, each chart of a layout keeps its own worker and canvas, linked by messages: charts render in parallel and only when they change, and 8 charts stay well inside the browser's context limit. See [decisions/0002-multi-chart-layouts.md](decisions/0002-multi-chart-layouts.md).)*
- The worker runs its own `requestAnimationFrame` loop and renders **only when something is dirty** (camera moved, data arrived, hover changed). After half a second with nothing to draw, a chart without a trade stream stops asking for frames and only looks once a second; input and data wake it.
- A frame is a list of passes per pane: background/grid → series (in z-order) → drawings → crosshair → text layer.

### 6.2 Pipelines

| Pipeline | Technique |
|---|---|
| Candles / OHLC bars | Instanced quads. One instance per bar (or per LOD bucket): the vertex shader builds body and wick from `(o,h,l,c)` read as per-instance vertex attributes (not a storage buffer: WebGL2 has none in vertex shaders, and attributes work on both backends). 1 draw call per chunk in view; volume reuses the same buffer. |
| Line / area / baseline | Instanced segments with miter/round joins in the vertex shader; area fill as a triangle strip to the baseline. Min/max spans when zoomed out. |
| Histogram / volume | Instanced quads. |
| Grid, separators, crosshair | Instanced pixel-snapped lines. |
| Drawings | Lines, rays, rectangles, channels, fib levels generated on the CPU (few vertices), drawn in one batched call. |
| Markers (trades, signals) | Instanced sprites from an icon atlas. |
| Regime / state strips | Instanced quads per state run (e.g. Bullish/Bearish bands) in their own pane. |

Hairlines are pixel-snapped in the vertex shader using the device pixel ratio, so 1 px lines stay crisp at every DPR.

### 6.3 Text

- **Phase 1:** a second `OffscreenCanvas` with a 2D context in the same worker, layered above the GPU canvas. Axis labels, price tags and legends use `fillText`. It is crisp, quick to build and good enough for a few hundred labels per frame.
- **Phase 2:** MSDF glyph atlas rendered in WebGPU (one instanced draw for all text), once benchmarks show the 2D layer costs more than about 1 ms per frame in heavy layouts.

### 6.4 Backends

- **WebGPU** (primary): Chromium-based WebView2 on Windows; WKWebView on recent macOS.
- **WebGL2** (fallback): via wgpu's GL backend, for systems without WebGPU (including current Linux WebKitGTK). Feature parity for everything except optional compute paths.
- A startup capability probe chooses the backend and reports it in the debug overlay.

### 6.5 Chart type catalogue

Lists of "40+ chart types" mix four different things: chart renderers, indicators (Bollinger, Keltner, Donchian), drawing tools (Gann fan, pitchfork, Fibonacci, Elliott labels) and analytics views (equity curve, efficient frontier). SpeedyCharts treats them separately. Indicators live in `speedycharts-ta` (section 8), drawing tools in analyses (section 9), and only real renderers are chart types. What a chart type costs to build depends on two questions: **what is on the x axis**, and **what data it needs**.

| Family | Chart types | x axis | Data needed | Engine work |
|---|---|---|---|---|
| Price over time | Candles, hollow candles, OHLC bars, line, step line, area, baseline, high-low, columns | bar index | OHLC | M1–M2 pipelines |
| Smoothed and volume-weighted | Heikin-Ashi, equivolume, volume-width candles | bar index (equivolume: x-offset column) | OHLCV | Derived series; x-offset column (5.6) |
| Price-driven bars | Renko, range bars, Kagi, three-line break, point & figure | bar index | OHLC (approximate) or ticks (exact) | `BarBuilder` (5.6); P&F uses an X/O sprite pipeline |
| Activity bars | Tick bars, volume bars, dollar bars | bar index | Ticks | `BarBuilder` |
| Order flow (section 18) | Footprint, cumulative delta, delta and imbalance bars, big-trade bubbles | bar index | Trades classified as buy/sell: exact from crypto feeds, estimated from Kite snapshots | `BarBuilder` + cell pipeline |
| Profiles (section 18) | Volume profile (visible range, fixed range, session, composite), Market Profile / TPO, delta profile; POC, value area, naked POC, initial balance | price on y, quantity on x, beside or inside the price pane | TPO: 1-minute bars (exact). Volume: 1-minute bars (approximate) or ticks (exact) | Profile pyramid; instanced bars and letter sprites |
| Order book (section 18) | DOM ladder, liquidity heatmap, depth chart, spread, time and sales | time / price | Level-2 depth snapshots (Kite: 5 levels) | Texture heatmap pipeline (section 14) |
| Comparison | Ratio, spread, relative strength, % change from a date, rolling correlation, rolling beta | bar index on a shared time axis | Two or more aligned series | Derived series with a time join |
| Value axis (XY) | Option payoff and valuation, Greeks, IV smile, OI by strike, histogram, scatter, QQ plot, box and violin plots, efficient frontier | a numeric value (price, strike, return) | Varies | New **XY pane** (below) |
| Grid | Correlation heatmap, seasonality heatmap, IV surface, P&L by price × date, sector treemap | two categories or values | Varies | Cell pipeline + treemap layout |
| Strategy and portfolio | Equity curve, drawdown, rolling Sharpe, Monte Carlo fan, attribution | bar index | Backtest output from the embedding app | Line/area/band series |

**Two renderers.** The live price chart is the GPU engine. Everything that is looked at rather than streamed is in `speedycharts-plot`: a JSON description (`type`, `data`, which columns to use, options) becomes a list of shapes, text and hover tips, drawn on a 2D canvas in the app, as SVG, or as PNG by the MCP server. It is a separate WASM module, loaded when first used, so the live chart's download does not grow. The catalogue in `crates/speedycharts-plot/src/examples.rs` is the full list, with an example of each. Maps draw GeoJSON shapes the caller supplies; there are no street tiles. Not included: isosurfaces, 3D meshes, volume rendering, streamtubes, cones, Smith charts and carpet plots.

Notes that keep this honest:

- **Comparison charts align on time, never on bar index.** Two symbols with different holidays are joined on bar time in the exchange calendar; a missing bar is shown as missing, not forward-filled.
- **Profiles and order flow differ most in the data they need** (section 18). TPO is exact from 1-minute bars; volume profiles from 1-minute bars are labelled approximate. Order flow needs every trade with its aggressor side: exact from crypto feeds, estimated from Kite's tick snapshots, and available only from the day recording starts.
- **The XY pane** is the one new building block. It has a numeric x scale (linear or log) instead of the bar index, and reuses the existing line, area, quad, sprite and text pipelines, the crosshair, and the drawing tools (horizontal and vertical lines, labels). Many charts in this table, including the option charts in section 17, are XY panes.
- **3D charts** are still pictures with a set angle. A grid view shows the same data, is easier to read precisely, and needs no new camera.

## 7. Interaction

- Pointer, wheel and keyboard events are captured on the main thread and forwarded raw to the worker. The forwarding is cheap: a fixed-size binary message, no React involvement. Recent browsers can also dispatch some events straight to the worker.
- **Camera:** `(first_visible_bar: f64, bar_spacing_px: f64)` for x; per-pane price scale (auto-fit or manual, linear/log/percent).
- **Pan:** drag with kinetic scrolling (velocity decay). **Zoom:** wheel/pinch around the cursor. **Price scale drag** to stretch. **Double-click** to reset.
- **Crosshair:** snaps to bar centres and (optionally) to OHLC values; drawn in the next frame after the pointer event, target ≤ 1 frame input-to-photon.
- **Hit-testing:** drawings are indexed in an R-tree (`rstar`) in chart space; series hit-tests use the bar index directly. Results drive hover highlights and selection.
- **Events to the UI:** selection changes, drawing created/edited, viewport changed, legend values under the crosshair. Throttled to ≤ 30 Hz and coalesced, so React never sees per-frame traffic.

## 8. Indicators (`speedycharts-ta`)

Each indicator is plain state with one step function, used in two modes:

```rust
pub trait Indicator: Send {
    fn outputs(&self) -> usize;                    // one or more f64 columns
    fn warmup(&self) -> usize;                     // first bar with any valid output
    fn update(&mut self, bar: &Bar, out: &mut [f64]); // next bar; NaN while warming up
    fn boxed_clone(&self) -> Box<dyn Indicator>;
}
```

- **Batch** = `batch(ind, &bars)`: run `update` over history.
- **Live** = `Live`: `push` when a bar opens, `revise_last` on every tick of the forming bar. `Live` keeps the state as of the last closed bar and replays only the forming bar from it, so a closed bar's values cannot change (no repainting), and live output is bit-for-bit the batch output once the bar closes. The chart draws the forming bar's values faded, as provisional.
- **Parity tests:** batch output against an independent reference written straight from each definition (several parameter sets, flat stretches included) within 1e-9 relative; live tick-by-tick replay against batch, bit for bit; the first valid bar against `warmup()`. Conventions follow TA-Lib: averages seeded with the simple mean of their first `p` inputs, Wilder smoothing `alpha = 1/p`, no true range on the first bar.
- **Catalog:** `catalog()` describes every indicator (parameters with ranges, outputs as line or histogram with default colours, guide levels, fixed pane range); the UI builds its menus and dialogs from it.
- **On the GPU:** each output is uploaded once per pyramid level as one f32 per point (the value at each group's last bar), in chunks with their own origin. Zooming never recomputes or re-uploads.

v1 set: SMA, EMA, WMA, RSI, MACD, ATR, Bollinger Bands, Donchian, Keltner, VWAP (session), Supertrend, Stochastic, ADX, OBV, volume MA. Since then: Regime, a strip of the market's state, and 127 more, most of them written as formulas.

**Formulas** (`formula.rs`, [FORMULAS.md](FORMULAS.md)) are compiled into a flat list of steps that run once per bar, each with its own state, so a formula is an `Indicator` like any other. Other symbols' bars are shared by name and matched by time. The parser limits size, depth and period, so typed text cannot freeze the chart.

**Candlestick patterns** (`patterns.rs`) are 61 rules after TA-Lib's. The engine scans the bars in view and names what it finds; they are a chart option, not an indicator.

**On another indicator.** `On` feeds one output of an indicator into another in place of the price; it is an `Indicator` itself, so history, live ticks and the tests treat it like any other. The engine draws it in its source's pane when that indicator is on the chart.

This crate has no GPU or I/O dependencies on purpose: applications that embed SpeedyCharts (for example a backtesting engine) can reuse the identical indicator code.

## 9. Analyses: annotations that last

Analysts treat their drawings as **work products**, not decoration: an Elliott wave count kept for years and revised as the market unfolds; signal arrows, target zones and a projected path published in a report; a template handed to a colleague. So drawings are designed to outlive sessions, timeframes, data corrections and machines.

### 9.1 Anchors: time and price, never bar index

Drawings are stored as anchors of **(UTC timestamp, price, price basis)**. The bar index is computed at render time for whatever timeframe is on screen.

- **Any timeframe.** A count drawn on daily shows correctly on weekly or 15-minute. Between two bars the index is interpolated linearly, so a timestamp inside a higher-timeframe bar lands inside the bar containing it (a Wednesday sits 2/7 into its weekly bar), and the mapping round-trips exactly.
- **Into the future.** Projections, target boxes and time cycles extend beyond the last bar. The time axis projects future bars from the exchange calendar, so a target drawn "3 weeks out" stays at the same date as new bars arrive. Built in M5 by inferring the calendar from the bars themselves (bar spacing, trading weekdays, intraday hours), which works for any source; exchange holiday lists can refine it later.
- **Data backfills and gaps** never move drawings, because nothing is tied to a bar's position.
- **Price basis** (with the adjusted series, M5 P1; drawings store raw prices until then). Each drawing records whether its prices are raw or corporate-action adjusted (and as of which adjustment). When a split or bonus happens, a 2019 wave count is rescaled with the chart instead of floating off it. On continuous futures, drawings record the roll-adjustment method and shift with the series when a roll changes back-adjusted prices.

### 9.2 Analysis = layers + drawings + notes, versioned

```
Analysis
 ├─ id, title, instrument (portable identity), tags, author
 ├─ view: timeframe, visible range, indicators and their params, price basis
 ├─ layers: [ { name: "Primary count", visible, locked, style }, { name: "Alternate count" }, { name: "Targets" } ]
 ├─ drawings: [ { id, layer, tool, anchors[], style, text, created, modified } ]
 ├─ notes: markdown, optionally pinned to a time/price
 └─ revisions: append-only history
```

- **Layers** keep alternate scenarios side by side (primary vs alternate wave count), each toggled, locked or coloured independently.
- **Revisions.** Every save appends a revision with a timestamp and an optional note ("wave 4 low revised"). A timeline slider shows the analysis as it stood on any date, and a diff view highlights drawings added, moved or removed between two revisions. Nothing is ever lost by editing.
- **Targets and invalidation levels as first-class objects.** A target zone, stop or invalidation line knows its price (and optional time window). The app tracks status (open / hit / invalidated, with the date) and lists them per analysis. Over time this becomes the analyst's own track record. Drawing-based alerts use the same objects.
- **Publish snapshot.** Freezes a revision plus the data version and renders a PNG/SVG with a title block (instrument, timeframe, "CMP on <date> = <price>", author), ready for a report or a post.

### 9.3 Tools for analyst workflows

Beyond lines, channels and Fibonacci (roadmap M5):

| Tool | Notes |
|---|---|
| Text labels and callouts | Anchored to time/price; optional leader line |
| Signal markers | Up/down arrows with label ("MACD buy signal"), anchored to a bar's high/low |
| Zones | Rectangles for consolidation boxes and target areas, with price labels at edges |
| Projection path | Polyline into the future (expected route to target) |
| Elliott wave | Impulse (1–5), corrective (A–B–C, W–X–Y), triangles; wave degrees with conventional label styles; optional rule checks shown as warnings (wave 3 not the shortest, wave 4 not overlapping wave 1, wave 2 not beyond the start of wave 1) |
| Fibonacci extensions and time zones | Measured from wave anchors |
| Regime strip | A pane showing categorical states over time (e.g. Bullish/Bearish bands from an indicator or drawn by hand) |

### 9.4 Sharing and templates

- **Open file format `.fcanalysis`** (JSON, versioned schema, documented in `docs/formats/`). It contains a portable instrument identity (exchange + symbol, plus ISIN/contract code where known; never internal IDs), UTC anchors, price basis, layers, styles, notes and optionally the revision history. Keys are written in a stable order, one analysis per file, so analyses diff cleanly and can be kept in **git or a synced folder** for team sharing.
- **Import** resolves the instrument through the local instrument master; unresolved symbols are mapped by the user once. Imported analyses open as a separate read-only layer until accepted.
- **Templates**, two kinds:
  - *Style templates* (symbol-independent): tool styles, layer setup, indicator set, colour scheme.
  - *Pattern templates*: a group of drawings stored relative to an anchor (bar offsets and % price offsets), so a standard target/fib/zone layout can be stamped onto any chart with one click.
- Shared files are **data only**: no code runs on import.

### 9.5 Storage

Analyses live in the `AppStore` (SQLite by default): an `analyses` table plus an append-only `analysis_revisions` table holding each revision as the same JSON as the file format. Import/export is therefore lossless. An optional "analyses folder" mode keeps one `.fcanalysis` file per analysis on disk as the source of truth, for users who sync with git or cloud folders.

## 10. Replay stories and sharing

Two related needs: show **what happened after a projection** ("on 15 Dec I said 4650 and 4850; here is every daily candle since"), and **share a working chart** with someone who can explore it, the way a Power BI report is shared as a link with working filters.

### 10.1 Replay stories

A replay story is built from an analysis revision:

```
Story
 ├─ analysis + revision (the projection as it was made, e.g. 2026-12-15)
 ├─ instrument(s), timeframe (daily / weekly, from the saved view)
 ├─ start = revision date, end = today or a chosen date
 ├─ pacing: frames per bar, hold on events, intro/outro hold
 └─ captions: title block, date counter, price and % change since projection
```

Playback starts with the chart frozen at the projection date (future bars hidden, drawings visible), then reveals one candle per step. **Events** pause the playback briefly and are labelled on the chart: a target zone touched or hit, an invalidation level broken, the projection path left behind. A closing frame summarises the outcome (targets hit with dates, maximum favourable and adverse move).

The same story can be:
- **watched** in the app (play, pause, step, scrub);
- **exported** as GIF, MP4 or WebM for WhatsApp, X, Telegram or a report;
- **shared** as an interactive link or file (10.2), where the viewer can press play themselves.

Export renders frames off-screen with the same engine (exact same look), then encodes:
- MP4/WebM via the browser's **WebCodecs** `VideoEncoder` (hardware-accelerated in WebView2/Chromium) and an MIT-licensed muxer;
- GIF via the `gif` crate with `color_quant` (both permissive licences). AGPL/GPL encoders (e.g. gifski, libimagequant) are avoided to keep SpeedyCharts MIT/Apache-2.0.

A month of daily candles is about 22 steps; with holds that is a 10–15 second clip, typically well under 2 MB as MP4.

### 10.2 Share packages and links

A **share package** contains exactly what the view needs and nothing else:

| Included | Not included |
|---|---|
| The analysis (selected revisions or all), layers, notes, story settings | Other analyses, watchlists, settings |
| Bars for the shared instruments, timeframe and date range only, as compressed binary columns | The rest of the local data, other timeframes' raw data |
| Indicator definitions (computed in the viewer from the bars) | API keys, tokens, account data, file paths |
| Optional "filters": a symbol picker over the bundled instruments, date range, layer and indicator toggles, revision timeline | |

Delivery options, from simplest to most controlled:

1. **Single HTML file.** Everything (viewer + data) in one self-contained file. Send it by email or chat; it opens offline in any modern browser (WebGPU or WebGL2). No server, no account.
2. **Static link.** `speedycharts publish` writes a static folder you upload to any static host you control (GitHub Pages, Cloudflare R2/Pages, S3). Optional **end-to-end encryption**: the package is encrypted and the key travels only in the URL fragment (`…/s/abc#key=…`), which browsers never send to the server, so the host stores data it cannot read.
3. **Self-hosted share server** (optional, later, `apps/share-server`): viewer sign-in, expiry, revocation, view counts, per-viewer watermark, and data served per viewport instead of as one package.

SpeedyCharts the project runs **no hosted service**; links always live on infrastructure the sharer controls.

### 10.3 "Can explore but can't download": what is actually possible

Anything a browser displays can, with effort, be extracted (developer tools, screen capture). Power BI's "no export" works the same way: it removes export features and limits what is sent; it does not make visible data secret. SpeedyCharts is honest about this and offers **deterrence**, not false guarantees:

- no export or copy features in the viewer; data shipped as compressed binary columns, never CSV/JSON;
- only the shared instruments, timeframe and range are included (a weekly share contains weekly bars, not the daily history behind them);
- optional encryption at rest and in transit (10.2 option 2), expiry and revocation (option 3);
- visible watermark (sharer, and the viewer's name with the share server);
- **video/GIF** when the data must not leave at all: the recipient gets pixels, not numbers.

### 10.4 Data licensing when sharing

Sharing a chart sends market data to other people. Broker and exchange terms usually allow personal use but restrict **redistribution**, especially of real-time data. The share dialog therefore:
- shows the data source and its licence note for each instrument (each adapter declares whether its data may be redistributed, and as what: real-time, delayed, end-of-day, or images only);
- defaults to the safest option the source allows (for example images/video only, or end-of-day bars), and warns before including anything else.
This is guidance, not legal advice; the sharer is responsible for their data's terms.

## 11. Data feeds

### 11.1 Adapter interface (native side)

```rust
#[async_trait]
pub trait Source: Send + Sync {
    fn id(&self) -> SourceId;
    fn capabilities(&self) -> Capabilities;        // live?, history intervals, max lookback, rate limits,
                                                   // redistribution policy (none / images only / EOD / delayed / real-time)
    async fn instruments(&self) -> Result<Vec<InstrumentDef>>;
    async fn history(&self, req: HistoryRequest) -> Result<BarStream>; // paged, rate-limited internally
    async fn subscribe(&self, ids: &[InstrumentRef], kind: StreamKind) -> Result<TickStream>;
}
```

**What runs where (as built in M3).** `speedycharts-feed` holds the parts with no I/O: the `Tick` /
`Bar` types, intervals and exchange sessions (`Interval`, `Session`: NSE hourly bars start at 09:15;
daily, weekly and monthly bars at local midnight), the tick → bar `BarBuilder` (O(1) per trade,
drained once per frame, late and out-of-session trades counted and dropped, empty intervals filled
for sources that do so), and the data-state rules (`FeedStatus` → live / delayed / replay / stale /
disconnected). Because it has no I/O it also compiles to WASM: in the browser, a source in the
worker hands trades to the engine, which aggregates them, merges the changed tail into the bars and
updates only that tail of the pyramid, the GPU chunks (written in place; buffers grow by GPU copy)
and every indicator (through `Live`, so closed bars never change). A badge on every chart shows the
state, the source and, when stale or disconnected, how long ago data last arrived; the last-price
tag turns grey whenever the data is not current. The `Source` trait below, for the native hub, is
still to come.

The feed hub:
- normalises every source to one `Tick` / `Bar` schema (UTC ns, f64 prices, source and quality flags);
- aggregates ticks into bars for any timeframe (1s … 1M) with exchange session rules;
- merges stored history with live data seamlessly (backfill gap on reconnect);
- applies **backpressure** with bounded channels; marks a stream stale on lag or disconnect, and shows that in the UI instead of silently drawing old data;
- writes completed bars to the store in batches, never per tick.

### 11.2 Planned adapters

| Adapter | Type | Notes |
|---|---|---|
| CSV / Parquet | History | Import anything; the base for tests and benchmarks |
| Binance (public) | Live + history | Free, 24/7, high message rate: the main test feed for the streaming path |
| Zerodha Kite Connect | Live + history | Indian equities, F&O, currency, MCX. User supplies their own API key and logs in daily through the broker's login flow; the app never stores the broker password |
| NSE / MCX bhavcopy | EOD history | Exchange daily files: per-contract OHLC, OI, settlement, including expired contracts |

*As built in M6* (`speedycharts-adapters`): Kite history (keys and the day's session in the OS keychain; login on Kite's page with the redirect caught on 127.0.0.1), NSE bhavcopy download (equities and futures, both file formats), and MCX bhavcopy file import. Daily bars are stamped 00:00 UTC of the trading date; futures contracts are named as Kite names them (`NIFTY26DECFUT`). Live quotes: below.

*Live Kite prices* (desktop app): `speedycharts-adapters/src/ticker.rs` holds one WebSocket on its own thread and hands parsed quotes to the shell, which sends them to the page as `kite-live` events named by instrument (`NSE:RELIANCE`). The address carries the access token, so errors never include it; order updates that Kite sends on the same socket are dropped unread. In the page, `live.ts` shares the connection between charts and the watchlist, and `liveBars.ts` turns quotes into bars with the same bar boundaries as stored data. `ChartHandle.updateLive` passes the bars on with the age of the data by the exchange's clock, which sets the badge.
| Others | — | Contributions welcome via the adapter trait (Upstox, Dhan, Alpaca, Polygon, Yahoo-style CSV, …) |

Credentials (API keys, access tokens) are stored in the OS keychain, never in config files or logs.

### 11.3 Store

Both default engines are embedded libraries (no server, nothing to install), which suits Windows desktops.

- **Bars: Parquet files.** Bars live in Parquet files partitioned by `source/instrument/timeframe/year` (time as a UTC millisecond timestamp, OHLCV as f64, exchange and UTC offset in the file metadata), so DuckDB, pandas or Polars can read them directly. The default `ParquetBarStore` reads and writes them with the pure-Rust `parquet` crate: writes merge by time and replace a year file atomically; reads load a time range. Resampling and gap checks live in `speedycharts-feed` (they follow exchange sessions). Built in M3 without DuckDB on purpose: the DuckDB crate either compiles DuckDB's C++ (a large build on every CI run) or downloads a prebuilt library to ship with the app. A DuckDB `BarStore` can be added behind the same trait when SQL over the files (ad-hoc queries, big resamples) is worth that cost.
- **Index.** The store root keeps `index.json` (every series' bar count, first and last time, exchange) and each series folder a `summary.json`; writes and deletes append the instrument to `changes.log`, and the next listing rescans only those. Listing 5,000 series reads two files and the folder names (0.18 s) instead of every Parquet footer (5 s on Windows).
- **App state: SQLite:** instruments, watchlists, layouts, drawings, indicator configs, settings. Small, transactional, single file. Built in M3 as instruments plus JSON documents by kind and key, with a versioned schema migrated on open.
- Store access sits behind two traits, `BarStore` and `AppStore`, so the backend is swappable.

| Backend | Status | When to use |
|---|---|---|
| Parquet + SQLite (embedded) | Default | Zero setup: the app works out of the box with no database server to install. Right for most users |
| **ClickHouse** (`speedycharts-store-clickhouse`) | Optional, for bars | You already run ClickHouse, keep large histories (years of 1-minute or tick data), or share data with an analytics stack. Bars go over HTTP as `RowBinary` into `ReplacingMergeTree` tables. App state stays in SQLite. Set up in [DATA_SOURCES.md](DATA_SOURCES.md#keeping-bars-in-clickhouse) |
| Custom | Via the traits | Embedding applications bring their own store |

The default stays embedded on purpose: a public desktop charting app should not require users to install and run a database server.

## 12. Public API (embedding)

### TypeScript (`@speedycharts/chart`)

```ts
const chart = await createChart(canvasHost, { theme: "dark", backend: "auto" });
const s = chart.addCandles({ priceScale: "right" });
s.setData(columns);            // { time: BigInt64Array, open: Float64Array, ... } (transferable)
s.update(bar);                 // live bar
chart.addIndicator(s, "ema", { period: 20 });
chart.on("crosshair", (e) => …);   // throttled
chart.setVisibleRange({ from, to });
```

`@speedycharts/react` wraps this as `<Chart/>`, `<ChartLayout/>`, and hooks. The React layer only passes commands and receives throttled events.

Data comes from the embedder through a provider interface, so any backend works:

```ts
interface DataProvider {
  resolve(symbol: string): Promise<InstrumentInfo>;            // name, exchange, tick size, sessions, timezone
  getBars(req: { symbol; interval; from; to }): Promise<BarColumns>;
  subscribe?(symbol: string, interval: string, onBar: (bar) => void): Unsubscribe;
  getOptionChain?(underlying: string, expiry?: string): Promise<OptionChain>;   // section 17.5
}
```

Analyses (section 9) load and save through `chart.analyses.import(json)` / `export()`, so websites can show an analyst's published drawings on a live chart.

### Web widgets (`@speedycharts/widgets`)

Drop-in widgets for any website, in the spirit of lightweight-charts plus TradingView-style widgets, as **Web Components** (framework-free, Shadow DOM for style isolation):

```html
<script type="module" src="https://cdn.jsdelivr.net/npm/@speedycharts/widgets/dist/widgets.js"></script>

<fc-chart symbol="NSE:RELIANCE" interval="1D" data-src="https://example.com/api" theme="dark"></fc-chart>
<fc-ticker-tape symbols="NSE:NIFTY,NSE:BANKNIFTY,MCX:GOLD" data-src="https://example.com/api"></fc-ticker-tape>
<fc-mini-chart symbol="BINANCE:BTCUSDT" range="1M"></fc-mini-chart>
```

| Widget | Renders with | Size budget (gzip) |
|---|---|---|
| `fc-ticker-tape` (scrolling prices) | DOM + CSS transform animation; pauses on hover, respects `prefers-reduced-motion` | ≤ 15 KB |
| `fc-ticker` / `fc-quote` (single or few symbols) | DOM | ≤ 10 KB |
| `fc-mini-chart` (sparkline/area with change %) | Canvas 2D | ≤ 25 KB |
| `fc-overview` (symbol card: price, change, mini chart, key stats) | DOM + Canvas 2D | ≤ 30 KB |
| `fc-market-table` / `fc-heatmap` (sector/index constituents) | DOM / Canvas 2D | ≤ 40 KB |
| `fc-chart` (full interactive chart, indicators, drawings, analyses) | The SpeedyCharts engine (WASM, WebGPU/WebGL2), loaded lazily | Engine budget set in M1 and enforced in CI |

Light widgets never load the WASM engine; only `fc-chart` does, and only when it scrolls into view.

**Data and licensing (the important difference from TradingView widgets):** TradingView's widgets ship with data TradingView licenses from exchanges. SpeedyCharts does not run a data service and cannot redistribute exchange data (real-time NSE/BSE/MCX redistribution needs an exchange licence). Widgets therefore get data from:
- the embedder's own API, via `data-src` (a documented REST + WebSocket convention) or a JavaScript `DataProvider`;
- built-in providers for public sources whose terms allow display (for example crypto exchanges' public market data), clearly labelled.
Every widget shows its data source and state (live / delayed / end-of-day), in line with principle 9.

**Constraints of running on other people's websites:**
- **No cross-origin isolation.** Most host pages don't send COOP/COEP headers, so SharedArrayBuffer is unavailable. Web embeds default to message-based input (the fallback in section 3); the desktop app keeps the shared control block.
- **Cross-origin workers.** Browsers refuse a worker script from a CDN origin, so the worker is bootstrapped from a `blob:` URL that imports the CDN module. If the page's Content-Security-Policy blocks blob workers or WASM (`'wasm-unsafe-eval'`), the widget falls back to the main-thread host or, for light widgets, needs nothing special. A CSP guide documents the exact directives.
- **Many widgets on one page** share one worker and one GPU device; each chart widget gets its own canvas. An `IntersectionObserver` pauses widgets that are off-screen, so a page with 20 widgets costs little.
- **Accessibility and SEO:** every widget renders a text fallback in the DOM (symbol, last price, change, data time), readable by screen readers and search engines.
- **Theming** through CSS custom properties (`--fc-up-color`, `--fc-font`, …) so widgets match the host site.
- **Licence:** MIT/Apache-2.0 allows commercial embedding with no required attribution link.

A hosted **widget builder** page (pick a widget, symbols, theme → copy the embed code) comes after the widgets themselves.

### Rust

The engine crates are usable directly from Rust (native wgpu surface), which is how a future native host or the analytics suite's native views would embed it.

## 13. Performance targets

Reference machine for targets: a mid-range desktop (8-core CPU, 2017-era 8 GB GPU, 1080p/1440p display). Benchmarks also report the machine used.

| Metric | Target |
|---|---|
| Pan/zoom frame time, 1 chart, 1M bars | p99 < 4 ms |
| 8 charts × 3 panes, live ticks | p99 < 8 ms |
| Cold open, 1M bars from local Parquet → first frame | < 150 ms |
| Sustained tick ingest into a visible chart | ≥ 200k ticks/s, zero dropped frames |
| Pointer → crosshair on screen | ≤ 1 frame |
| Memory per 1M OHLCV bars incl. LOD | ≤ 48 MB |
| Main-thread long tasks (>50 ms) caused by the chart | 0 |
| Idle CPU with 8 static charts | ~0% (no rendering when nothing changes) |

Baselines: the same scenarios run with lightweight-charts (Canvas 2D) and ChartGPU (WebGPU, main thread), plus SciChart's JavaScript Chart Performance Suite as an external yardstick. Every published result states hardware, OS, browser/WebView version, dataset, warm-up, run count and percentiles. Results are published in `bench/RESULTS.md` per release.

## 14. Future extensions the design allows

- **Heatmaps / order-book depth:** a texture-based pipeline sharing the same camera and scales.
- **Footprint / volume profile:** now designed in section 18.
- **Native host mode:** `speedycharts-render` drawing into a native window via wgpu.
- **Plugin indicators:** WASM components (wasmtime/jco) with the same `Indicator` interface, sandboxed.
- **Python bindings** for `speedycharts-ta` via PyO3.
- **MCP server** (built: `crates/speedycharts-mcp`, see [MCP.md](MCP.md)): lets an AI assistant work with the charts through the Model Context Protocol over stdio. Offline tools read the store with `speedycharts-store`, compute indicators with `speedycharts-ta` and render PNG snapshots on the CPU (`tiny-skia` and a built-in bitmap font, so no GPU or window is needed). Live tools (`open_chart`, `add_indicator`, `draw_level`, `draw_trendline`, `draw`, `list_drawings`, `clear_drawings`, `set_visible_range`) reach an open app through a bridge on 127.0.0.1. The app opts in and long-polls the bridge, and the bridge refuses other web origins. Drawings arrive as the editor's `paste` command, so each is one undo step. View-only: SpeedyCharts has no trading.

## 15. Testing strategy

- **Unit tests:** scales, time math, LOD correctness (bucket extremes equal brute force), indicator math.
- **Property tests (`proptest`):** batch == incremental for every indicator; LOD at every level preserves min/max.
- **Golden image tests:** render scenes headless with wgpu (native) and compare to reference PNGs with a tolerance; run in CI on a software adapter.
- **Protocol tests:** Rust ↔ TypeScript message codecs round-trip.
- **Soak tests:** 8-hour replay of a recorded feed; memory and frame time must stay flat.
- **Benchmarks:** `criterion` for Rust hot paths; a browser harness (Playwright) that records frame times from the debug overlay.

## 16. Security and privacy

- No telemetry.
- Broker credentials and tokens only in the OS keychain; never logged.
- Adapters talk only to the hosts their source documents; no third-party proxies.
- Tauri capabilities restricted to what the app uses (file access scoped to the data directory).

## 17. Option strategy valuation

The aim: you describe an option strategy (a plan), and SpeedyCharts shows what it is worth across prices and dates, before you trade it and while you hold it. Then, after expiry, a replay shows what actually happened to it.

### 17.1 The plan

A **strategy plan** is a list of legs plus assumptions:

```
StrategyPlan
 ├─ underlying: instrument (index, stock, future, commodity)
 ├─ legs: [ { kind: call | put | future | stock, side: buy | sell, qty (lots + lot size),
 │            strike, expiry, entry price (or "at market") } ]
 ├─ market: spot or forward, IV per leg (from the chain, or a flat/skew assumption), rate, dividends
 ├─ scenario: valuation dates (today, T+n days, expiry), IV shift, price range
 └─ costs: optional cost model supplied by the embedding app (brokerage, taxes, exercise charges)
```

- **Templates** create plans by rule, not by fixed strikes, so one template works on any underlying and any day: straddle, strangle, iron condor, iron fly, butterfly, bull/bear call and put spreads, ratio spreads, calendars, diagonals, covered call, protective put, collar. Strikes are picked by offset from ATM, by premium, or by delta ("sell the 16-delta strangle").
- **A plan is an analysis object** (section 9). It is anchored to the date it was made, versioned with revisions, saved in `.fcanalysis`, shareable as a template, and tracked: breakevens and max loss become target and invalidation objects, with status (open, hit, expired) and dates.

### 17.2 The valuation views

All views recompute live as you drag a strike, change a date or shift IV. A four-leg plan over 400 price points and 30 dates is about 50,000 option valuations, well under a millisecond in Rust/WASM, so sliders run at the frame rate.

| View | What it shows |
|---|---|
| **Payoff and valuation chart** (XY pane, x = underlying price) | P&L at expiry (the classic hockey-stick lines), today's model value (T+0) and any chosen dates in between. Profit and loss areas shaded; breakevens, max profit and max loss (marked "unlimited" where so); current price; ±1σ and ±2σ expected-move bands from IV; model probability of profit. |
| **Greeks panes** under the payoff chart, sharing its x axis | Position delta, gamma, theta and vega against price, for the same dates. |
| **P&L by price × date** (grid) | Rows are prices, columns are days to expiry, cells are coloured by P&L. Shows how time decay and price movement interact. |
| **Plan on the price chart** | On the ordinary candle chart, the price × date P&L grid is drawn in the empty space to the right of the last candle, up to expiry, with breakeven lines and the expected-move cone. The plan sits next to the analyst's targets and projections (section 9). |
| **Plan replay** | After expiry (or at any later date), a replay story (section 10.1) walks the real price path through that P&L map, day by day, with the plan's value updating. This is the options version of "what happened after my projection". |
| **Compare plans** | Two or more plans overlaid on one payoff chart (for example, an iron condor against a short strangle). |

Every value shown says which assumptions produced it: model, IV source (chain, flat or shifted), sticky-strike or sticky-delta scenarios, and the data's timestamp. A probability of profit is labelled as a model probability under risk-neutral assumptions, not a forecast.

### 17.3 Related option charts

These use the same XY and grid panes and the same chain data:

- IV smile/skew per expiry; IV term structure; IV surface (grid first, 3D later).
- Open interest and change in OI by strike; put-call ratio over time; max pain.
- IV rank and IV percentile over time, against realised volatility.
- Gamma exposure (GEX) by strike. It needs an assumption about who holds which side of the open interest, so the assumption is shown on the chart.

### 17.4 Pricing (`speedycharts-options`)

A crate with no GPU or I/O dependencies (like `speedycharts-ta`), so it compiles for WASM, native and, later, Python.

- **Models:** Black-76 on the forward/futures price (the default; it avoids estimating dividends) and Black-Scholes-Merton with a continuous yield. NSE index and stock options are European-style, so this covers Indian markets. American-style pricing (Bjerksund-Stensland) is later, for markets that need it.
- **Forward:** taken from the same-expiry future, or implied from put-call parity at the strikes nearest the money.
- **Implied volatility:** Newton's method from a good starting estimate, with a bisection fallback so it always converges or reports "no solution" (for example, prices below intrinsic value). A faster solver ("Let's Be Rational") replaces it if profiling shows the need.
- **Greeks:** analytic delta, gamma, theta, vega and rho per leg, summed by position.
- **At expiry:** payoff from the settlement price. Index options are cash-settled; Indian stock options are physically settled, and the plan shows that as a note on the expiry line.
- **Tests:** published textbook values, put-call parity and Greeks-versus-finite-difference property tests, and IV round trips.

### 17.5 Data

Option chains come through an optional `DataProvider` capability:

```ts
getOptionChain?(underlying: string, expiry?: string): Promise<OptionChain>;   // strikes, bid/ask/last, volume, OI, optional IV
```

SpeedyCharts computes IV and Greeks itself when the source gives only prices. Lot sizes, contract specs, costs and margin are market-specific and come from the embedding app. For Indian markets, the analytics suite supplies chains (live from Kite, history from NSE F&O bhavcopy), lot sizes, the Indian cost model, and the margin for a plan from Kite Connect's basket margin endpoint.

## 18. Profiles and order flow

Both families answer "where did trading happen, and who was aggressive?", not just "where did price go?". They share the price-bin machinery below, but need very different data.

### 18.1 One profile engine, many windows

Every profile is a histogram over price bins: some quantity, added up per price level, over a window of bars or trades. The six common variants are one computation with different windows and quantities:

| Profile | Window | Quantity per price bin |
|---|---|---|
| Visible range volume profile (VRVP) | The bars currently on screen; recomputed as you pan and zoom | Volume |
| Fixed range volume profile | A time range you draw: a drawing object anchored in time, saved with the analysis (section 9) | Volume |
| Session volume profile | Each trading session separately (NSE 09:15–15:30, MCX by commodity; pre-open included or not, as you choose) | Volume |
| Composite volume profile | Several sessions merged: a date range, the last *n* days, or sessions you select. Sessions can be merged and split by hand | Volume |
| Market Profile (TPO) | Each session, cut into periods (default 30 minutes, lettered A, B, C, …) | Count of periods that traded at the price |
| Delta profile | Any of the windows above | Buy volume minus sell volume (needs order-flow data, 18.3) |

Statistics computed from any profile:

- **POC** (point of control): the bin with the most volume or TPOs.
- **Value area** (VAH/VAL): 70% by default, built outward from the POC by the standard two-bins-at-a-time rule.
- **HVN/LVN:** high- and low-volume nodes.
- **Naked POC:** a previous session's POC that price has not traded through since; extended forward as a line until it is touched.
- **Developing POC and value area:** where POC and value area stood at each bar of the session, as line series. Each bar's value is final once the bar closes, so nothing repaints (principle 8).
- **TPO-only marks:** initial balance (first hour, adjustable), single prints, poor highs/lows, the open and close period, and range extensions.

### 18.2 Making profiles fast and honest

- **Bins.** The base bin is the instrument's tick size, or a multiple of it for wide-ranging instruments. For display, adjacent bins merge by powers of two so a profile shows a readable number of rows at any zoom. POC and value area are always computed on the base bins and stay the same at every zoom.
- **Profile pyramid.** Like the bar LOD pyramid (5.4), each session's profile is computed once and cached, and weekly and monthly profiles are built from them. A visible-range profile over ten years is then a sum of a few dozen cached profiles, plus partial sessions at the two edges built from bars. Panning stays within the frame budget, and live ticks update only the current session.
- **Accuracy by data source.** Every profile is labelled with how it was built, so the user always knows what they are looking at (principle 9):

| Data | TPO | Volume profile |
|---|---|---|
| Ticks | exact | exact |
| 1-minute bars | effectively exact: a period's range is the union of its 1-minute ranges | approximate: each bar's volume is spread evenly across its high-low range |
| Daily bars | not possible | rough: whole-day volume spread across the day's range; labelled as such |

For Indian stocks this works well in practice: Kite gives 1-minute history from about 2015, so TPO is exact and volume profiles are good approximations over a long history, without any tick data.

- **Rendering.** Volume profiles are instanced horizontal bars (split into buy/sell colours when order-flow data exists), drawn at a pane edge (VRVP) or inside a session's time span. TPO letters are instanced sprites from a glyph atlas, because a month of sessions is tens of thousands of letters. Zoomed out, letters collapse into blocks.

### 18.3 Order flow: what the data allows

Order-flow charts need **every trade, with its aggressor side** (did the buyer lift the offer or the seller hit the bid?). Where that comes from decides how exact a chart can be, so the source is part of the chart's label:

| Source | What it provides | Order-flow quality |
|---|---|---|
| Crypto exchanges (e.g. Binance trade stream, the first live source in M3) | Every trade, with an aggressor flag | **Exact.** Used to build and test these charts first. |
| Kite Connect (NSE, BSE, MCX) | Live tick snapshots: last price and quantity, cumulative volume, total bid/ask quantity, 5-level depth. Several trades can fall between two snapshots, and there are no historical ticks | **Estimated.** Volume between snapshots is classified with the quote rule (at or above the ask = buy, at or below the bid = sell), falling back to the tick rule (up-tick = buy). Labelled "estimated from snapshots". History exists only from the day recording starts. |
| Paid tick vendors (Indian tick-by-tick or bid/ask-stamped feeds) | Every trade, often with bid/ask at the time | Close to exact. Added as adapters only if the estimates prove too rough. |

**Recording.** The feed hub can record ticks and depth for a watchlist to the store (Parquet with DuckDB, or ClickHouse when used). A few hundred instruments for a full day amounts to a few million rows, which both stores handle easily. Recording gaps (disconnects, app closed) are stored and shown on the chart as gaps, never filled.

### 18.4 Order-flow charts

| Chart | What it shows | Built on |
|---|---|---|
| **Footprint** | For each bar and price level: bid × ask volume, or delta, or total. Highlights diagonal imbalances (for example 300% or more), stacked imbalances, each bar's POC, and unfinished auctions | Cell pipeline. Numbers are drawn only when the cell is large enough to read; zoomed out, a footprint becomes a colour heatmap |
| **Cumulative delta (CVD)** | Running buy − sell volume as a line or candles, reset per session or continuous; divergences against price | Derived series |
| **Delta and imbalance bars** | Bars that close when net delta or an imbalance threshold is reached | `BarBuilder` (5.6) |
| **Big-trade bubbles** | Trades above a size threshold as circles sized by quantity, on the price chart | Instanced sprites |
| **Trade-size distribution** | Histogram of trade sizes for a window | XY pane |
| **DOM ladder** | Live depth by price level, with recent traded volume | React panel (DOM), fed from the hub |
| **Liquidity heatmap** | Resting bid/ask size by price over time | Texture heatmap pipeline (section 14) |
| **Depth chart** | Cumulative bid and ask quantity against price | XY pane |
| **Bid-ask spread** | Spread over time | Line series |
| **Time and sales** | The tape: time, price, size, side | Virtualised table in React |

With Kite's 5 depth levels, the DOM ladder and liquidity heatmap show only the inside of the book. The chart states the depth it has instead of implying a full book.
