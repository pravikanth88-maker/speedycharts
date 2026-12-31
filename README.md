# SpeedyCharts

Free, open-source charts, from candles to order flow to Sankey: a desktop app for stocks and crypto, and a chart library for JavaScript and React. Drawn with Rust and WebGPU. An alternative to TradingView charts that runs on your own computer, with no account.

**[Website and live demo](https://pravikanth88-maker.github.io/speedycharts/)** · [All 105 chart types](https://pravikanth88-maker.github.io/speedycharts/charts.html) · [Profiles and order flow](https://pravikanth88-maker.github.io/speedycharts/order-flow.html) · [Widgets](https://pravikanth88-maker.github.io/speedycharts/widgets.html)

![SpeedyCharts showing live hourly BTCUSDT candles with moving averages, volume, RSI and MACD](docs/images/chart.png)

## Download

**[Get the newest version](https://github.com/pravikanth88-maker/speedycharts/releases/latest)** for Windows (`.msi`), macOS (`.dmg`) or Linux (`.AppImage`).

The installers carry no paid Windows or Apple certificate, so your system warns that the developer is unknown the first time. On Windows choose **More info → Run anyway**; on macOS allow it under **System Settings → Privacy & Security**.

This is an early release: please [report what breaks](https://github.com/pravikanth88-maker/speedycharts/issues). To put the charts in your own site or app, install [`@speedycharts/chart`](https://www.npmjs.com/package/@speedycharts/chart) or [`@speedycharts/react`](https://www.npmjs.com/package/@speedycharts/react) ([how](docs/EMBEDDING.md)), or use the [ready-made widgets](docs/WIDGETS.md).

## What it does

- **Charts:** candles, hollow candles, OHLC, Heikin-Ashi, Renko, line, area and baseline, on linear, log, percent or indexed scales, from one second to ten years of 1-minute bars. Up to 8 linked charts, saved layouts, watchlists, symbol search and a command palette (Ctrl+K).
- **Indicators:** 143, never repainting, and usable on each other (an EMA of an RSI).
- **Formulas and comparisons:** type `TCS / INFY` or `ema(9) - ema(21)` where you type a symbol; compare symbols by price, percent or indexed to 100 ([how](docs/FORMULAS.md)).
- **Screener (desktop):** find the stored symbols that meet a condition, such as `rsi(close, 14) < 30 and close > sma(close, 200)` ([how](docs/SCREENER.md)).
- **Candlestick patterns:** one click finds and names 61 of them on the chart.
- **Drawing:** 93 tools anchored in time and price, with magnet, undo, layers and alerts.
- **Analyses:** save drawings with notes and revisions, follow their targets, replay what happened next as a GIF or video, and share one HTML file that opens offline.
- **Volume and order flow:** volume profiles, TPO profiles, footprints, cumulative delta, order book and liquidity heatmap.
- **105 more chart types:** bars, pies, heatmaps, treemaps, Sankey, networks, maps, 3D, Kagi, seasonality, efficient frontier and more, from stored prices, a pasted table or your own app.
- **Options:** strategy plans with payoff, Greeks and P&L by price and date; option chain, volatility smile and open interest.
- **Data:** Binance, Yahoo Finance, Zerodha Kite, NSE and MCX bhavcopy, CSV and Parquet, and [any price API](docs/DATA_SOURCES.md#1-an-api-by-its-address) you have a key for. Bars are kept in local Parquet files, or [in ClickHouse](docs/DATA_SOURCES.md#keeping-bars-in-clickhouse) if you run it. Every chart says whether its data is live, stale or replayed, and can mark gaps and suspect bars.
- **For your own site:** a TypeScript library, a React component and [web widgets](docs/WIDGETS.md).
- **View-only:** SpeedyCharts never places orders.

## Screenshots

| Order book, depth and liquidity heatmap | Volume profile by day and visible range |
|---|---|
| ![One-second BTCUSDT candles over a heatmap of resting orders, with the order book beside them](docs/images/order-book.png) | ![BTCUSDT with a volume profile for each day and one at the right edge](docs/images/volume-profile.png) |

| TPO profile | Footprint, delta and cumulative delta |
|---|---|
| ![BTCUSDT with a lettered TPO profile for each day](docs/images/tpo-profile.png) | ![BTCUSDT one-minute footprint chart with delta below](docs/images/footprint.png) |

| Drawing tools | Candlestick patterns, named in one click |
|---|---|
| ![BTCUSDT with a Fibonacci retracement, trend line, zone and measured move](docs/images/drawings.png) | ![BTCUSDT hourly candles with candlestick patterns named](docs/images/patterns.png) |

| Linked charts, with a formula as a symbol | Option strategy planner (example prices) |
|---|---|
| ![Four linked charts: BTCUSDT, ETHUSDT, SOLUSDT and the ratio of ETH to BTC](docs/images/layout.png) | ![An iron condor with its legs, payoff curve, breakevens and Greeks](docs/images/options.png) |

20 of the [105 more chart types](https://pravikanth88-maker.github.io/speedycharts/charts.html):

[![Twenty chart types, among them Sankey, 3D surface, treemap, chord, violin and gauge](docs/images/chart-types.png)](https://pravikanth88-maker.github.io/speedycharts/charts.html)

## Why

Many web charts are built from page (DOM or SVG) elements, or redraw every visible candle on the page's own thread. More bars then mean more work for the page, and a busy page makes the chart stutter. SpeedyCharts adds no page elements for its bars, and moves the work to the GPU and off the UI thread:

- **Rust engine compiled to WebAssembly, running in a Web Worker**, so UI work can never drop a chart frame.
- **WebGPU instanced rendering** (WebGL2 fallback): bar data is uploaded once, and panning/zooming only moves the camera.
- **Level-of-detail pyramid**, so zooming out over millions of bars stays smooth and still shows true highs and lows.
- **One indicator library** used for both full history and live ticks, tested to give identical results.
- **Any data source** through one adapter interface: CSV/Parquet, Binance, Zerodha Kite Connect, NSE/MCX exchange files, and more.
- **Embeddable:** use the engine from TypeScript, React or Rust in your own application.

Speed is the start, not the whole point. SpeedyCharts also aims to fix what chart users complain about most ([research](docs/RESEARCH.md)):

- **No limits** on charts, indicators, drawings, alerts or layouts.
- **Data you can trust**: every chart shows whether its data is live, delayed, stale or replayed, and marks gaps and suspect bars.
- **No repainting**: indicator values on closed bars never change.
- **Drawing tools built in**, synced across timeframes and layouts.
- **Market-aware time axis**: exchange sessions, holidays, adjusted/unadjusted prices, futures roll markers.
- **Your data stays yours**: open formats, export anything, no account.
- **Works without WebGPU**, via a WebGL2 fallback.
- **Analyses that last**: drawings anchored to time and price (correct on every timeframe, through splits and futures rolls), layers for alternate wave counts, full revision history, tracked targets, and an open file format to share analyses and templates.
- **Replay stories and share links**: replay "what happened after my projection" candle by candle with target hits marked, export it as GIF/MP4, or share an interactive chart as a single file or link that others can explore but that carries only the data you chose.
- **105 more chart types**: bars, pies, histograms, box plots, heatmaps, treemaps, Sankey, networks, maps, 3D, Kagi, seasonality, efficient frontier and more, from your stored prices, a pasted table or an AI assistant (**Charts** in the toolbar).
- **Embed anywhere**: an npm library plus drop-in web widgets (full chart, ticker tape, mini chart, overview) that work on any website with your own data.

## Targets

| Metric | Target |
|---|---|
| Pan/zoom over 1M bars | p99 frame time < 4 ms |
| 8 charts × 3 panes with live ticks | p99 frame time < 8 ms |
| Open 1M bars from disk to first frame | < 150 ms |
| Live tick ingest | ≥ 200k ticks/s, no dropped frames |

These are goals, not measurements. [bench/RESULTS.md](bench/RESULTS.md) says what has been measured so far, and how.

## Docs

- [Getting started](docs/GETTING_STARTED.md)
- [Data sources](docs/DATA_SOURCES.md): import your own, or write an adapter.
- [Embedding](docs/EMBEDDING.md) and [web widgets](docs/WIDGETS.md): charts in your own pages.
- File formats: [analyses](docs/formats/fcanalysis.md), [option chains](docs/formats/option-chain.md), [option plans](docs/formats/option-plan.md).
- [Technical report](docs/TECHNICAL_REPORT.md): what is built, how it works, what was measured and what is open.
- [Architecture](docs/ARCHITECTURE.md): how it works and why.
- [Roadmap](docs/ROADMAP.md): milestones with acceptance criteria.
- [Research](docs/RESEARCH.md): user problems, similar projects, and what we learned from them.
- [AI assistants (MCP)](docs/MCP.md): let Claude or another MCP client read your data, render charts and drive the app.
- [Releasing](docs/RELEASING.md)
- [Contributing](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md)

## Run it locally

You need Rust (stable, with the `wasm32-unknown-unknown` target), Node 22+, pnpm, and `wasm-bindgen-cli` at the version pinned in `Cargo.toml`:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130
pnpm install
```

| Command | What it does |
|---|---|
| `pnpm dev` | Build the WASM engine (debug) and start the web app at http://localhost:5173 |
| `pnpm desktop` | The same app in the Tauri desktop window |
| `pnpm build` | Release WASM + production web build |
| `cargo test --workspace` | Rust tests |
| `pnpm test` | TypeScript tests |
| `pnpm build:packages` | The npm packages, ready to publish |
| `node scripts/build-site.mjs --serve` | The website (`site/`) at http://localhost:5180 (after `pnpm build:packages`) |
| `node examples/widgets/server.mjs` | Web widgets with made-up data at http://localhost:8787 (after `pnpm build:packages`) |

### Your own data

Without data files the app shows a synthetic series. To chart real bars in development, put JSON files in `data/bars/` (git-ignored; never commit market data) with an `index.json` listing them:

```json
[{ "symbol": "RELIANCE", "file": "RELIANCE.json", "bars": 6704 }]
```

Each file holds columns, with `time` in seconds since the Unix epoch (UTC):

```json
{ "symbol": "RELIANCE", "exchange": "NSE", "interval": "1d", "source": "kite",
  "time": [...], "open": [...], "high": [...], "low": [...], "close": [...], "volume": [...] }
```

The dev server serves them at `/__data/bars/`.

The desktop app (`pnpm desktop`) reads bars from the local store instead: Parquet files, one per series and year, readable by any Parquet tool. Import CSV, Parquet or the JSON files above with the store tool. Development builds keep the store in `data/store/` (git-ignored); set `SPEEDYCHARTS_STORE` to use another folder.

```powershell
cargo run -p speedycharts-store --release -- import data/bars/RELIANCE.json
```

```powershell
cargo run -p speedycharts-store --release -- import my_bars.csv --instrument "NIFTY 50" --exchange NSE --utc-offset 19800 --store data/store
```

```powershell
cargo run -p speedycharts-store --release -- list --store data/store
```

CSV files may use any common delimiter and column names (`date`/`time`/`timestamp`, `open`, `high`, `low`, `close`, `volume`), with ISO, `DD-MM-YYYY` or epoch times. Times without a zone are taken as exchange time at `--utc-offset`. The timeframe is detected from the bar spacing. `info <source> <instrument> <timeframe>` lists missing bars (exchange holidays show up as gaps).

Release builds keep the store in the user's data folder, so give release builds of the tool `--store data/store` to share the development store.

### AI assistants (MCP)

`speedycharts-mcp` lets an AI assistant work with your charts through the Model Context Protocol. It can list your stored series, read bars, compute indicators, render chart snapshots and draw any of the 105 chart types from your prices or its own table, with no app running. With the app linked (`?mcp=1`, or **AI assistant bridge (MCP)** in the command palette), it can also open charts, add indicators and draw levels and trendlines in your window. It is view-only. Releases from 0.2.1 on include it ready to use; see [docs/MCP.md](docs/MCP.md) for how to set it up. To build it and use the development store:

```powershell
cargo build -p speedycharts-mcp --release
```

```powershell
claude mcp add speedycharts -- C:\path\to\speedycharts\target\release\speedycharts-mcp.exe --store C:\path\to\speedycharts\data\store
```

### Frame-pacing bench

Open http://localhost:5173/?bench=1, or start the desktop app with the environment variable `SPEEDYCHARTS_BENCH=1`, to run the M0 frame-pacing bench. Results are saved to `bench/results/`.

## Tech

Rust · wgpu (WebGPU / WebGL2) · WebAssembly · TypeScript · React · Tauri 2 · Apache Arrow / Parquet · SQLite

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. The candlestick patterns follow TA-Lib's rules: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
