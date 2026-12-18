# fastchart architecture

Status: design, pre-code (v0.1, December 2026). Everything here is a plan; sections will be updated as code proves or disproves it.

## 1. Goals

fastchart is a financial charting engine and desktop app, built to be:

1. **Fast:** pan and zoom over millions of bars at the display's refresh rate, with live ticks, on mid-range hardware.
2. **Smooth:** no dropped frames caused by UI work, garbage collection, data loading or indicator math.
3. **Friendly:** a modern UI (layouts, drawing tools, indicators, watchlists, command palette) that is pleasant for daily use.
4. **Multi-source:** any market data source plugs in through one adapter interface (broker APIs, exchange files, crypto exchanges, CSV/Parquet).
5. **Embeddable:** the engine is a library first. The desktop app is one consumer; other applications (for example a backtesting or analytics suite) embed the same engine.

### Non-goals (for now)

- Order entry and trading. fastchart displays data; trading belongs to applications that embed it.
- A scripting language like Pine. Indicators are Rust (built-in) at first; a plugin story comes later (see roadmap).
- Mobile apps.
- Order-book heatmaps (Bookmap-style). The architecture leaves room for them (see 12), but they are not in the first releases.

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
│    series store: chunked SoA columns + LOD pyramid · incremental indicators (fastchart-ta)           │
│         ▲ binary batches (ArrayBuffer transfer / SharedArrayBuffer ring)                              │
├─────────┼────────────────────────────────────────────────────────────────────────────────────────────┤
│  NATIVE SIDE  ── Rust (Tauri core, tokio)                                                            │
│    feed hub: source adapters · normaliser · tick → bar aggregation · subscription fan-out            │
│    local store: DuckDB (bars, over Parquet) · SQLite (instruments, layouts, drawings, settings)      │
└──────────────────────────────────────────────────────────────────────────────────────────────────────┘

Browser build: the same main thread + worker; the feed hub runs as a separate local process and is
reached over WebSocket (binary frames). Nothing else changes.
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

### Input path: shared control block

Pointer position, buttons, wheel delta, modifier keys and canvas size/DPR are written by the main thread into a small `SharedArrayBuffer` control block (a fixed layout of a few dozen bytes, with a sequence counter). The worker reads it at the start of each frame. Discrete events (click, key press, drag end) still go as messages so none are lost. This avoids one `postMessage` per mouse move and keeps input-to-photon at one frame. Mochart uses the same technique. SharedArrayBuffer needs cross-origin isolation (COOP/COEP), which the Tauri custom protocol sets; without it, the host falls back to per-frame coalesced messages.

## 4. Repository layout

```
fastchart/
  crates/
    fastchart-model/    time & price math, scales, series store, chunking, LOD pyramid  (no GPU, no I/O)
    fastchart-ta/       technical indicators: batch + incremental, same code             (no GPU, no I/O)
    fastchart-render/   wgpu pipelines, WGSL shaders, text layer, frame graph
    fastchart-engine/   panes, layouts, input, camera, crosshair, drawings, hit-test, replay, sync
    fastchart-wasm/     wasm-bindgen API for the worker; message protocol
    fastchart-feed/     source adapter trait, normaliser, bar aggregation, subscriptions (native)
    fastchart-store/    DuckDB bar store (Parquet files), SQLite app store (native)
    fastchart-adapters/ one module per source: csv, parquet, binance, kite, nse-bhavcopy, mcx-bhavcopy, …
  apps/
    desktop/            Tauri 2 app (Rust side wires feed + store; web side is packages/app)
    feedd/              standalone feed hub process for the browser build
  packages/
    protocol/           TypeScript types + codecs for worker and feed messages (generated from Rust)
    chart/              @fastchart/chart: framework-free TS wrapper that owns the worker
    react/              @fastchart/react: React bindings (<Chart/>, <ChartLayout/>, hooks)
    app/                the desktop/web app UI (React)
  bench/                benchmark harness, datasets, baseline comparisons
  examples/             minimal embeds (vanilla TS, React)
  docs/
```

Dependency rule: `model` and `ta` depend on nothing GPU- or I/O-related, so they compile anywhere (WASM, native, Python bindings later). `render` depends on `model`; `engine` on `model`, `render`, `ta`; `wasm` on `engine`. Native-only crates (`feed`, `store`, `adapters`) never enter the WASM build.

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

## 6. Rendering

### 6.1 Surface and frame structure

- One `OffscreenCanvas` per **window**, transferred to the worker. All panes of all charts in that window render into it using viewports and scissor rects. This avoids per-pane GPU contexts and the browser's context limit.
- The worker runs its own `requestAnimationFrame` loop and renders **only when something is dirty** (camera moved, data arrived, hover changed). An idle chart costs nothing.
- A frame is a list of passes per pane: background/grid → series (in z-order) → drawings → crosshair → text layer.

### 6.2 Pipelines

| Pipeline | Technique |
|---|---|
| Candles / OHLC bars | Instanced quads. One instance per bar (or per LOD bucket): the vertex shader builds body and wick from `(o,h,l,c)` read from a storage buffer. 1 draw call per chunk in view. |
| Line / area / baseline | Instanced segments with miter/round joins in the vertex shader; area fill as a triangle strip to the baseline. Min/max spans when zoomed out. |
| Histogram / volume | Instanced quads. |
| Grid, separators, crosshair | Instanced pixel-snapped lines. |
| Drawings | Lines, rays, rectangles, channels, fib levels generated on the CPU (few vertices), drawn in one batched call. |
| Markers (trades, signals) | Instanced sprites from an icon atlas. |

Hairlines are pixel-snapped in the vertex shader using the device pixel ratio, so 1 px lines stay crisp at every DPR.

### 6.3 Text

- **Phase 1:** a second `OffscreenCanvas` with a 2D context in the same worker, layered above the GPU canvas. Axis labels, price tags and legends use `fillText`. It is crisp, quick to build and good enough for a few hundred labels per frame.
- **Phase 2:** MSDF glyph atlas rendered in WebGPU (one instanced draw for all text), once benchmarks show the 2D layer costs more than about 1 ms per frame in heavy layouts.

### 6.4 Backends

- **WebGPU** (primary): Chromium-based WebView2 on Windows; WKWebView on recent macOS.
- **WebGL2** (fallback): via wgpu's GL backend, for systems without WebGPU (including current Linux WebKitGTK). Feature parity for everything except optional compute paths.
- A startup capability probe chooses the backend and reports it in the debug overlay.

## 7. Interaction

- Pointer, wheel and keyboard events are captured on the main thread and forwarded raw to the worker. The forwarding is cheap: a fixed-size binary message, no React involvement. Recent browsers can also dispatch some events straight to the worker.
- **Camera:** `(first_visible_bar: f64, bar_spacing_px: f64)` for x; per-pane price scale (auto-fit or manual, linear/log/percent).
- **Pan:** drag with kinetic scrolling (velocity decay). **Zoom:** wheel/pinch around the cursor. **Price scale drag** to stretch. **Double-click** to reset.
- **Crosshair:** snaps to bar centres and (optionally) to OHLC values; drawn in the next frame after the pointer event, target ≤ 1 frame input-to-photon.
- **Hit-testing:** drawings are indexed in an R-tree (`rstar`) in chart space; series hit-tests use the bar index directly. Results drive hover highlights and selection.
- **Events to the UI:** selection changes, drawing created/edited, viewport changed, legend values under the crosshair. Throttled to ≤ 30 Hz and coalesced, so React never sees per-frame traffic.

## 8. Indicators (`fastchart-ta`)

Each indicator implements one trait used in two modes:

```rust
pub trait Indicator {
    type Params: Serialize + DeserializeOwned;
    type Output;                                   // one or more f64 columns
    fn new(params: Self::Params) -> Self;
    fn update(&mut self, bar: &Bar) -> Self::Output;   // incremental, O(1) amortised
    fn revise_last(&mut self, bar: &Bar) -> Self::Output; // live bar changed, not a new bar
    fn warmup(&self) -> usize;                     // bars before output is valid
}
```

- **Batch** = run `update` over history (with SIMD-friendly fast paths where it helps).
- **Live** = `revise_last` on every tick of the forming bar, `update` when a new bar opens. Signals on a provisional bar are flagged as provisional.
- **Parity tests:** batch output, incremental output, and a reference implementation (TA-Lib where available) must agree within 1e-9 relative.

v1 set: SMA, EMA, WMA, RSI, MACD, ATR, Bollinger Bands, Donchian, Keltner, VWAP (session), Supertrend, Stochastic, ADX, OBV, volume MA.

This crate has no GPU or I/O dependencies on purpose: applications that embed fastchart (for example a backtesting engine) can reuse the identical indicator code.

## 9. Data feeds

### 9.1 Adapter interface (native side)

```rust
#[async_trait]
pub trait Source: Send + Sync {
    fn id(&self) -> SourceId;
    fn capabilities(&self) -> Capabilities;        // live?, history intervals, max lookback, rate limits
    async fn instruments(&self) -> Result<Vec<InstrumentDef>>;
    async fn history(&self, req: HistoryRequest) -> Result<BarStream>; // paged, rate-limited internally
    async fn subscribe(&self, ids: &[InstrumentRef], kind: StreamKind) -> Result<TickStream>;
}
```

The feed hub:
- normalises every source to one `Tick` / `Bar` schema (UTC ns, f64 prices, source and quality flags);
- aggregates ticks into bars for any timeframe (1s … 1M) with exchange session rules;
- merges stored history with live data seamlessly (backfill gap on reconnect);
- applies **backpressure** with bounded channels; marks a stream stale on lag or disconnect, and shows that in the UI instead of silently drawing old data;
- writes completed bars to the store in batches, never per tick.

### 9.2 Planned adapters

| Adapter | Type | Notes |
|---|---|---|
| CSV / Parquet | History | Import anything; the base for tests and benchmarks |
| Binance (public) | Live + history | Free, 24/7, high message rate: the main test feed for the streaming path |
| Zerodha Kite Connect | Live + history | Indian equities, F&O, currency, MCX. User supplies their own API key and logs in daily through the broker's login flow; the app never stores the broker password |
| NSE / MCX bhavcopy | EOD history | Exchange daily files: per-contract OHLC, OI, settlement, including expired contracts |
| Others | — | Contributions welcome via the adapter trait (Upstox, Dhan, Alpaca, Polygon, Yahoo-style CSV, …) |

Credentials (API keys, access tokens) are stored in the OS keychain, never in config files or logs.

### 9.3 Store

Both default engines are embedded libraries (no server, nothing to install), which suits Windows desktops.

- **Bars: DuckDB.** Bars live in Parquet files partitioned by `source/instrument/timeframe/year`; DuckDB (via the `duckdb` crate) queries them for range loads, resampling to other timeframes, gap checks and imports, and returns Arrow batches that map straight into series columns. The hot "open a chart" path can also read a single Parquet file directly with `arrow-rs` when that is faster; benchmarks decide.
- **App state: SQLite:** instruments, watchlists, layouts, drawings, indicator configs, settings. Small, transactional, single file.
- Store access sits behind two traits, `BarStore` and `AppStore`, so the backend is swappable.

| Backend | Status | When to use |
|---|---|---|
| DuckDB + SQLite (embedded) | Default | Zero setup: the app works out of the box with no database server to install. Right for most users |
| **ClickHouse** (`fastchart-store-clickhouse`) | Optional backend, planned for M6 | You already run ClickHouse, keep large histories (years of 1-minute or tick data), or share data with an analytics stack. Bars via `RowBinary`/`ArrowStream`; app state as versioned rows in `ReplacingMergeTree` tables |
| Custom | Via the traits | Embedding applications bring their own store |

The default stays embedded on purpose: a public desktop charting app should not require users to install and run a database server.

## 10. Public API (embedding)

### TypeScript (`@fastchart/chart`)

```ts
const chart = await createChart(canvasHost, { theme: "dark", backend: "auto" });
const s = chart.addCandles({ priceScale: "right" });
s.setData(columns);            // { time: BigInt64Array, open: Float64Array, ... } (transferable)
s.update(bar);                 // live bar
chart.addIndicator(s, "ema", { period: 20 });
chart.on("crosshair", (e) => …);   // throttled
chart.setVisibleRange({ from, to });
```

`@fastchart/react` wraps this as `<Chart/>`, `<ChartLayout/>`, and hooks. The React layer only passes commands and receives throttled events.

### Rust

The engine crates are usable directly from Rust (native wgpu surface), which is how a future native host or the analytics suite's native views would embed it.

## 11. Performance targets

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

## 12. Future extensions the design allows

- **Heatmaps / order-book depth:** a texture-based pipeline sharing the same camera and scales.
- **Footprint / volume profile:** instanced cells per price level, from tick data.
- **Native host mode:** `fastchart-render` drawing into a native window via wgpu.
- **Plugin indicators:** WASM components (wasmtime/jco) with the same `Indicator` interface, sandboxed.
- **Python bindings** for `fastchart-ta` via PyO3.
- **MCP server** (`apps/mcp`): lets an AI assistant drive the chart app through the Model Context Protocol. Tools such as `open_chart(symbol, interval)`, `add_indicator`, `draw_level` / `draw_trendline`, `set_visible_range`, `get_visible_bars` (downsampled summary), `snapshot` (PNG), `list_drawings`. Local stdio transport only, view-only (fastchart has no trading). Useful for "show me RELIANCE daily with 50/200 EMA and mark last year's high", and for automated visual testing of the engine.

## 13. Testing strategy

- **Unit tests:** scales, time math, LOD correctness (bucket extremes equal brute force), indicator math.
- **Property tests (`proptest`):** batch == incremental for every indicator; LOD at every level preserves min/max.
- **Golden image tests:** render scenes headless with wgpu (native) and compare to reference PNGs with a tolerance; run in CI on a software adapter.
- **Protocol tests:** Rust ↔ TypeScript message codecs round-trip.
- **Soak tests:** 8-hour replay of a recorded feed; memory and frame time must stay flat.
- **Benchmarks:** `criterion` for Rust hot paths; a browser harness (Playwright) that records frame times from the debug overlay.

## 14. Security and privacy

- No telemetry.
- Broker credentials and tokens only in the OS keychain; never logged.
- Adapters talk only to the hosts their source documents; no third-party proxies.
- Tauri capabilities restricted to what the app uses (file access scoped to the data directory).
