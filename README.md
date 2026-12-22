# SpeedyCharts

A fast, smooth financial charting engine and desktop app: Rust + WebGPU for rendering, React for the UI, and pluggable market data sources.

> **Status: M3–M5b, most of M6, M7/M10 core.** A WASM engine draws candles, hollow candles, OHLC, Heikin-Ashi, line, area and baseline charts with WebGPU or WebGL2, in a Web Worker or on the main thread. Linear, log and percent price scales; volume overlaid or in its own resizable pane. 15 indicators (SMA, EMA, WMA, Bollinger, Donchian, Keltner, VWAP, Supertrend, RSI, MACD, Stochastic, ATR, ADX, OBV, volume MA), parity-tested and repaint-free, over the price or in their own panes. It pans, zooms and stays at 60 fps from one day to ten years of 1-minute bars through a level-of-detail pyramid. Dark and light themes. Live data: follows Zerodha Kite quotes (desktop app, your own login) and streams Binance trades (or a synthetic replay at up to 200,000 trades/s) into the chart, updating only the newest bars and indicators, with a live/stale badge on every chart. The desktop app opens bars from a local Parquet store, with an import tool for CSV and Parquet files. **95 drawing tools** across 9 grouped flyout categories (lines, channels, pitchforks, Fibonacci & Gann, patterns, Elliott waves, cycles, forecasting & volume profiles, auto-mitigating supply/demand zones, brushes & shapes, annotations, measurers, and single/multi-leg options overlays), anchored in time and price with magnet, undo, layers, right-click context menu (copy/paste drawings, local alerts, style toggles), and saving per instrument. Layouts of up to 8 linked charts, symbol search, watchlists, a command palette (Ctrl+K), saved layouts, export, and a data health overlay that marks gaps and suspect bars. Includes **`speedycharts-options`** (Black-76/BSM pricing, IV solver, analytic Greeks, 9 strategy templates) with an interactive **Options Strategy Payoff & Greeks** modal (expiry + T+0 curves and price × date P&L heatmap), and **`@speedycharts/react`** for React apps. Data from Zerodha Kite (your own API key), NSE bhavcopy (downloaded) and MCX bhavcopy (imported).

## Why

Most web charting libraries redraw every visible candle on the CPU each frame. SpeedyCharts moves the work to the GPU and off the UI thread:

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
- **Embed anywhere**: an npm library plus drop-in web widgets (full chart, ticker tape, mini chart, overview) that work on any website with your own data.

## Targets

| Metric | Target |
|---|---|
| Pan/zoom over 1M bars | p99 frame time < 4 ms |
| 8 charts × 3 panes with live ticks | p99 frame time < 8 ms |
| Open 1M bars from disk to first frame | < 150 ms |
| Live tick ingest | ≥ 200k ticks/s, no dropped frames |

These are goals, not measurements. Benchmarks will be published in `bench/RESULTS.md` as milestones land.

## Docs

- [Architecture](docs/ARCHITECTURE.md): how it works and why.
- [Roadmap](docs/ROADMAP.md): milestones with acceptance criteria.
- [Research](docs/RESEARCH.md): user problems, similar projects, and what we learned from them.
- [AI assistants (MCP)](docs/MCP.md): let Claude or another MCP client read your data, render charts and drive the app.
- [Contributing](CONTRIBUTING.md)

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

`speedycharts-mcp` lets an AI assistant work with your charts through the Model Context Protocol. It can list your stored series, read bars, compute indicators and render chart snapshots, with no app running. With the app linked (`?mcp=1`, or **AI assistant bridge (MCP)** in the command palette), it can also open charts, add indicators and draw levels and trendlines in your window. It is view-only. See [docs/MCP.md](docs/MCP.md) for how to set it up.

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

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
