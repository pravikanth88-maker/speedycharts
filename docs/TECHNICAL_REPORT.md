# SpeedyCharts technical report

What SpeedyCharts is, how it is built, what works today, what was measured, and what is still open. Written 2026-12-22 for commit `9eafe2a`; the states of releases, idle charts, graphics recovery and the screener were brought up to date on 2026-12-29.

[ARCHITECTURE.md](ARCHITECTURE.md) began as the plan and gives the reasons behind the design; [ROADMAP.md](ROADMAP.md) tracks the milestones. This report describes **the code as it is**, and section 16 lists where it differs from the plan.

## Contents

1. [Summary](#1-summary)
2. [Goals and rules](#2-goals-and-rules)
3. [The whole system](#3-the-whole-system)
4. [Code map](#4-code-map)
5. [How bars are held](#5-how-bars-are-held)
6. [How a frame is drawn](#6-how-a-frame-is-drawn)
7. [Live data](#7-live-data)
8. [Data sources](#8-data-sources)
9. [Storage](#9-storage)
10. [Features](#10-features)
11. [AI assistants (MCP)](#11-ai-assistants-mcp)
12. [Embedding](#12-embedding)
13. [Security and privacy](#13-security-and-privacy)
14. [Testing and builds](#14-testing-and-builds)
15. [Measured results](#15-measured-results)
16. [Where the code differs from the plan](#16-where-the-code-differs-from-the-plan)
17. [Milestones](#17-milestones)
18. [Not done and not tested](#18-not-done-and-not-tested)
19. [Reference lists](#19-reference-lists)

## 1. Summary

SpeedyCharts is a financial charting engine, a desktop and web app, a set of npm packages and web widgets, and an MCP server for AI assistants. It is open source (MIT or Apache-2.0) and view-only: it never places orders.

The engine is Rust, compiled to WebAssembly. It runs in a Web Worker and draws with the graphics card through WebGPU, or WebGL2 where WebGPU is missing. The interface is React. The desktop app is the same interface inside Tauri, with a native Rust side for storage and broker connections.

| | Today |
|---|---|
| Rust crates | 15, plus the desktop app |
| TypeScript packages | 5 |
| Code | about 60,000 lines, tests included (about 43,000 of Rust) |
| Live chart styles | 8: candles, hollow candles, OHLC bars, Heikin-Ashi, line, area, baseline, Renko |
| Other chart types | 105 |
| Drawing tools | 93 |
| Indicators | 143, which can also be computed from one another, plus your own formulas |
| Candlestick patterns | 61, found and named on the chart |
| Charts in one window | up to 8, with linked symbol, timeframe, crosshair and range |
| Data sources | Binance, Zerodha Kite, NSE bhavcopy, MCX bhavcopy, CSV, Parquet |
| Web widgets | 7 |
| MCP tools | 19 |
| Automatic tests | 250 Rust and 40 web tests pass; 2 more need the internet or a ClickHouse server and are run by hand |
| Best streaming result | 8 charts, each fed 200,000 trades a second: 60 fps, no dropped frames |

Nothing has been released yet: there are no published installers or npm packages.

## 2. Goals and rules

The goals are speed, smoothness, a friendly interface, many data sources, and easy embedding. These rules decide how the code is written:

1. **The chart never shares a thread with the interface.** React runs on the page's main thread, the engine in a worker, so a slow menu can't delay a frame.
2. **Data moves as binary columns**, not JSON, wherever it moves often. (Binance itself sends JSON; it is parsed once, in the worker.)
3. **Upload once, move the camera.** Panning and zooming change a few numbers, not the bars on the graphics card.
4. **Never draw far more bars than there are pixels.** Zoomed-out views use merged bars that keep the true highs and lows.
5. **Measure claims.** A figure is quoted with the conditions it was measured in.
6. **Exact numbers on the processor, small numbers on the graphics card.**
7. **One implementation per indicator**, for history and live data alike.
8. **No repainting.** Once a bar closes, its indicator values never change.
9. **Tell the truth about the data.** Live, delayed, replayed, stale and disconnected data are labelled; gaps and suspicious bars can be marked.
10. **No artificial limits** on indicators, drawings or saved layouts. A layout holds up to 8 charts.

Not goals: order entry, a scripting language, mobile apps, and a hosted service.

## 3. The whole system

```
┌───────────────── Browser, or the desktop app's web view ─────────────────┐
│ MAIN THREAD: React and TypeScript                                        │
│   toolbars, menus, watchlist, layouts, settings, dialogs                 │
│        │ commands and mouse state              ▲ stats, hover, drawings  │
│        ▼                                       │                         │
│ CHART WORKER, one per chart: Rust as WebAssembly                         │
│   bars, detail levels, indicators, drawings, input, layout of panes      │
│   graphics card (WebGPU or WebGL2) + a 2D canvas for text                │
│   Binance stream or replay                                               │
└──────────────┬───────────────────────────────────────────────┬───────────┘
               │ Tauri commands and events (desktop)            │ localhost,
               │ /__store routes (development server)           │ if switched on
┌──────────────▼──────────────────────────────┐   ┌─────────────▼───────────┐
│ NATIVE RUST                                 │   │ MCP SERVER              │
│   Kite, NSE and MCX adapters                │   │   for AI assistants     │
│   Parquet bars, SQLite app data, recordings │◄──┤   reads the same store  │
│   optional ClickHouse, OS keychain          │   │                         │
└─────────────────────────────────────────────┘   └─────────────────────────┘
```

**Two ways to run the engine.** The worker is the default. The same engine can run on the main thread, for pages whose security policy forbids workers. The TypeScript host owns the frame clock and the input; the engine only answers `setInput` and `frame(now)`. See [decision 0001](decisions/0001-render-host.md).

**Two kinds of chart.** The live price chart is the engine above. The other 105 types are drawn by `speedycharts-plot`, a separate WebAssembly file that is downloaded when first used.

### Technology

| Part | Choice | Reason |
|---|---|---|
| Engine | Rust (edition 2024) to WebAssembly with `wasm-bindgen` 0.2.130 | Predictable speed without garbage-collection pauses; the same code runs natively |
| Graphics | `wgpu` 31 | One renderer for WebGPU and WebGL2, and for a native window later |
| Interface | React 19, TypeScript 7, Vite 8 | Dialogs, menus and accessibility are far easier with web technology |
| Desktop | Tauri 2 | A native Rust side and a smaller footprint than Electron |
| Bars on disk | Parquet (the pure-Rust `parquet` crate) | Compact, and readable by DuckDB, pandas and Polars |
| App data | SQLite, built in | One file, nothing to install |
| Drawing lookup | `rstar` R-tree | Finds the drawing under the mouse quickly |

## 4. Code map

### Rust crates

Lines include tests.

| Crate | Lines | What it does |
|---|---|---|
| `speedycharts-model` | 3,100 | Bars, detail levels, camera and axis ticks, dates, price profiles, order-flow data |
| `speedycharts-ta` | 6,000 | Indicators, formulas, candlestick patterns |
| `speedycharts-screen` | 600 | The screener: stored series that meet a condition |
| `speedycharts-options` | 2,200 | Option prices, implied volatility, Greeks, plans, chain analytics |
| `speedycharts-plot` | 8,700 | The 105 other chart types |
| `speedycharts-draw` | 7,000 | Drawing tools, editor, undo, hit-testing |
| `speedycharts-render` | 1,400 | The graphics card: pipelines, buffers, one shader file |
| `speedycharts-engine` | 7,100 | The live chart: panes, input, studies, profiles, order flow, data health |
| `speedycharts-feed` | 800 | Trades to bars, exchange sessions, resampling, live/stale rules |
| `speedycharts-wasm` | 1,100 | The engine's browser interface |
| `speedycharts-plot-wasm` | 30 | The other chart types' browser interface |
| `speedycharts-store` | 2,500 | Parquet bars, SQLite, recordings, import; the `speedycharts-store` command |
| `speedycharts-store-clickhouse` | 700 | Optional: bars in a ClickHouse server |
| `speedycharts-adapters` | 3,400 | Kite, NSE, MCX, recording, keychain; the `speedycharts-data` command |
| `speedycharts-mcp` | 3,000 | The MCP server |

`model`, `ta`, `options`, `plot`, `draw` and `feed` touch neither the graphics card nor the disk or network, so they run anywhere. The native-only crates (`store`, `store-clickhouse`, `screen`, `adapters`, `mcp`) never enter the browser build.

### Apps and packages

| Folder | What it is |
|---|---|
| `apps/desktop` | The Tauri desktop app: storage, Kite login and quotes, recording, downloads, updates |
| `packages/chart` | `@speedycharts/chart`: the framework-free library, with both hosts and the Binance and replay feeds |
| `packages/react` | `@speedycharts/react`: the `<SpeedyChart>` component |
| `packages/widgets` | `@speedycharts/widgets`: seven web components |
| `packages/app` | The app's interface, for browser and desktop, and the viewer used in shared files |
| `packages/bench` | A comparison bench against lightweight-charts |

## 5. How bars are held

**The horizontal axis is the bar number, not time.** Bar 0, 1, 2 and so on are equally spaced, so nights, weekends and holidays leave no holes. Each bar's time is looked up when a label, a drawing or a linked chart needs it.

**Columns.** Time, open, high, low, close and volume are separate arrays of 64-bit numbers. Reading one column for a million bars runs through contiguous memory, which is what processors do fastest.

**Chunks.** On the graphics card, bars are in chunks of 65,536. A full chunk is not uploaded again as new bars arrive; only the changed end is written.

**Detail levels.** Level 0 is the series itself. Each further level merges pairs from the level before, so level *j* holds groups of 2^*j* bars: first open, highest high, lowest low, last close, total volume. When zoomed out, the engine draws the finest level whose groups are wide enough on screen. A frame therefore handles at most a few hundred bars, whether the series has a thousand or a million, and no spike is lost. Tests compare every level with a brute-force calculation.

**Precision.** The graphics card works with 32-bit numbers, which hold about seven digits. Positions are therefore sent relative to the chunk's first bar and prices relative to the chunk's own base price. The offset to the view is worked out in 64 bits on the processor, so a deep zoom doesn't jitter.

## 6. How a frame is drawn

1. **Input.** The page writes mouse position, buttons, wheel, keys and size into a 112-byte block of shared memory. The worker reads it once per frame. A counter tells the worker if it caught the block half-written. Wheel, drag and key values are running totals, so no movement is lost or counted twice. Without shared memory (most other people's web pages), the page sends at most one message per frame instead.
2. **Live data.** Trades collected since the last frame are handed to the engine in one batch.
3. **Is anything different?** If not, the frame ends here and the graphics card does nothing.
4. **Layout.** The engine places the panes, picks the detail level, finds the visible high and low, and sets one camera per pane and chunk.
5. **Draw.** One instanced draw call per visible chunk and series. The shader builds each candle's body and wick from its numbers. Lines, areas, rectangles, smooth-edged segments and filled shapes have their own pipelines.
6. **Text.** Labels are drawn on a 2D canvas above the graphics canvas, in the same worker.
7. **Report.** Cursor shape, the time under the crosshair and frame statistics go back to the page.

If the graphics device is lost (for example after a driver reset), the engine reports it. The app then makes the chart again with the same data, drawings and view, and gives up with a message after three losses within a minute. A page that embeds the package is told through `onStats` (`deviceLost`) and has to make a new chart itself.

**Several charts.** Each chart in a layout has its own worker, engine and canvas, so they compute in parallel and an idle chart costs almost nothing. Links between them are small messages: the time under the crosshair and the visible time range. See [decision 0002](decisions/0002-multi-chart-layouts.md).

## 7. Live data

### From a trade to the screen

```
exchange → WebSocket → buffer → once per frame → bar builder → changed end only:
                                                                 detail levels
                                                                 graphics chunks
                                                                 indicators
```

- The bar builder does a fixed, small amount of work per trade. It knows sessions: NSE hourly bars start at 09:15, and weeks on Monday.
- Late trades and trades outside the session are counted and dropped.
- Because trades are drained once per frame, 100 or 200,000 trades a second cause the same number of redraws.
- When a chart widget is scrolled out of view, it stops drawing and takes trades in once a second.
- The view follows new bars only while the newest bar is in view, so it doesn't jump while you study history.

### Is it really live?

| Badge | Meaning |
|---|---|
| LIVE | Data is arriving and is current |
| DELAYED | The source is known to be behind |
| REPLAY | Generated or replayed data |
| STALE | Nothing has arrived for too long |
| DISCONNECTED | The connection is down |

When data isn't current, the last-price tag turns grey and the badge shows how old the data is.

### Binance

History comes over REST and trades over WebSocket, without a key. After a drop the chart reconnects, waiting 1, 2, 4 and up to 30 seconds, and fetches the bars it missed. The first bar after connecting is replaced by the exchange's own once it closes, so no trade is counted twice.

### Kite (desktop app)

One WebSocket serves every chart and the watchlist, for up to 3,000 instruments. Kite sends **snapshots, about one a second per instrument, not every trade**. A chart first catches up with Kite's own candles and then builds the forming bar from the quotes. It fetches Kite's candles again within a minute, every five minutes, and after a reconnect, because snapshots can miss trades. Order updates on the same connection are dropped unread.

### Replay generator

It makes trades at any chosen rate, and is what the streaming measurements in section 15 used.

## 8. Data sources

| Source | Gives | Notes |
|---|---|---|
| Binance | History, live trades, order book | Every trade, with the side that started it |
| Zerodha Kite Connect | History at every Kite interval, live quotes, option chains | Uses your own API key and Kite's own login page; stays under 3 history requests a second |
| NSE bhavcopy | Daily equities since 1994, futures since 2000 | Both of the exchange's file formats; expired contracts included; not adjusted for splits |
| MCX bhavcopy | Daily futures | From files you save yourself, as the site refuses scripted downloads |
| CSV | Any bars | Finds the delimiter, column names, time format and timeframe |
| Parquet and saved Kite replies | Any bars | 192 million one-minute bars of 202 instruments imported in 76 seconds, into 2.4 GB |

**Timeframes:** 1s, 1m, 3m, 5m, 15m, 30m, 1h, 2h, 4h, day, week and month, as far as the data allows. Longer bars are built from the finest stored ones. One-second charts need a one-second source, which today is Binance.

**Data health** marks gaps, impossible bars, likely unadjusted splits and extreme moves. **Adjusted prices** and joined futures contracts are worked out from the prices themselves, so check them before relying on them.

## 9. Storage

### Bars: Parquet files (default)

```
<store>/<source>/<instrument>/<timeframe>/<year>.parquet
```

Each file holds one calendar year of one series: time in UTC milliseconds, and open, high, low, close and volume as 64-bit numbers. Exchange and time zone are in the file's metadata. A write merges by time and replaces the year's file in one step, so an interrupted write can't leave half a file. An index makes listing 5,000 series take 0.18 seconds instead of 5.

### App data: SQLite

Two tables: `instruments`, and `documents`, which holds JSON by kind and key (layouts, watchlists, drawings, analyses, settings). The schema has a version and is upgraded on opening. In a browser, this data is in the browser's local storage instead.

### Recordings

Trades and order-book snapshots are kept in Parquet files whose names say which period they cover. A hole between files means nobody was recording, and the chart says so.

### ClickHouse (optional)

For people who already run it. Bars go into two tables, `bars` and `series`. Both are `ReplacingMergeTree`, so writing a bar again replaces it. Drawings and settings stay in SQLite. It passes the same tests as the Parquet store against a stand-in server, but has not been run against a real one.

## 10. Features

### Charts and layout

- Linear, log and percent scales; volume over the price, in its own pane, or hidden; dark and light themes.
- Drag with momentum, wheel zoom at the pointer, stretchable price axis, resizable panes, full keyboard control, and the bar under the cursor read out for screen readers.
- Layouts of 1, 2, 3, 4, 6 or 8 charts. The workspace is saved as you work, and named layouts can be saved and shared.
- Symbol search by typing, watchlists, a command palette (Ctrl+K), and bar replay.
- Export of bars, drawings, layouts and pictures.
- A [screener](SCREENER.md) over the stored symbols (desktop).

### Indicators

143, listed in section 19. Each is one step function, used for history and for live bars. Most are written as formulas in the language users type ([FORMULAS.md](FORMULAS.md)). Independent calculations agree for 141 of them (16 in the Rust tests, 117 with pandas, 8 more with TA-Lib); `pivots` and `vwap_bands` have no such check yet. Tests also check that live replay equals the full calculation bit for bit, and check that closed bars never change. An indicator can be computed from another, such as an EMA of an RSI.

### Formulas, comparisons and patterns

- The symbol search takes formulas over any stored or Binance symbols: `TCS / INFY`, `ema(9) - ema(21)`.
- Other symbols can be drawn over the chart by actual price, percent change, indexed to 100, or on a scale of their own.
- The Patterns button marks and names 61 candlestick patterns with TA-Lib's rules. They agree with TA-Lib's own output on every one of 400,000 generated bars.

### Drawings

- 93 tools in 9 groups, listed in section 19.
- Drawings are anchored to **time and price**, so they stay in place on every timeframe and can reach into the future.
- Select, move, resize, snap to prices, copy, undo and redo; layers; templates; favourites; shortcuts.
- Elliott impulse waves are checked against the wave rules. Supply and demand zones end when price breaks them.
- A price alert can be set on a drawing. It works while the app is open.

### Analyses, stories and sharing

- An analysis keeps drawings with notes and revisions, and shows what changed between two of them. Targets and stops are followed with the dates they were hit. The [file format](formats/fcanalysis.md) is documented.
- A story replays what happened after an analysis, bar by bar, and exports as GIF or video.
- **Share** writes one HTML file that opens offline and holds only the bars you chose. It can be encrypted. Someone determined can still extract data they can see.

### Options

- Black-76 and Black-Scholes-Merton prices, a binomial tree for American options, implied volatility and Greeks.
- Plans with any number of legs, including futures and stock, with exact expiry profit, loss and breakevens.
- Payoff, Greeks and a price-by-date grid; a plan can be drawn on the price chart.
- Option chain views: smile, term structure, surface grid, open interest, put-call ratio, max pain, gamma exposure and IV rank.

These are model values, not advice or forecasts.

### Profiles and order flow

- Volume profiles for the visible range, a fixed range, each session or several sessions; Market Profile with letters, initial balance, single prints, and poor highs and lows; naked and developing points of control.
- Footprints, delta, cumulative delta, big trades, spread, a liquidity heatmap, the order book, and the trade list.
- Bars closed by number of trades, volume, range, delta or imbalance.
- Every profile says what it was made from. Buy and sell sides are exact on Binance and **estimated** on Kite, and are labelled so.

### 105 more chart types

The **Charts** window draws them from stored symbols, a pasted table or an example, with tips under the pointer and PNG and SVG export. One JSON description becomes a list of shapes and text, so the app, the PNG and the SVG show the same picture. They accept up to 200,000 rows and don't update live.

## 11. AI assistants (MCP)

`speedycharts-mcp` lets Claude or another MCP client work with charts. The assistant starts it and talks to it over standard input and output. Setup is in [MCP.md](MCP.md).

| Works without the app | Needs the app open |
|---|---|
| `list_series`, `get_bars`, `list_indicators`, `indicator`, `formula`, `find_patterns`, `snapshot`, `list_drawing_tools`, `list_chart_types`, `chart` | `app_status`, `open_chart`, `add_indicator`, `add_formula`, `show_patterns`, `remove_indicators`, `draw_level`, `draw_trendline`, `draw`, `list_drawings`, `clear_drawings`, `set_visible_range`, `show_chart` |

Pictures are drawn on the processor, so no window or graphics card is needed. For the live tools, the app must be opened with `?mcp=1` or switched on in the command palette. The link listens only on this computer and refuses other web pages. Nothing in it can place an order.

## 12. Embedding

- **npm library:** `createChart(...)` with bars, live updates, indicators, drawings and pictures. See [EMBEDDING.md](EMBEDDING.md).
- **React:** the `<SpeedyChart>` component.
- **Widgets:** `fc-ticker`, `fc-ticker-tape`, `fc-mini-chart`, `fc-overview`, `fc-market-table`, `fc-heatmap` and `fc-chart`. Only `fc-chart` loads the engine. See [WIDGETS.md](WIDGETS.md).
- **Your own data:** widgets take a web address or a JavaScript data provider. SpeedyCharts supplies no exchange data.

| Download | Size | Limit |
|---|---|---|
| Light widgets (gzip) | 10.5 KB | 15 KB |
| All widget scripts (gzip) | 62.9 KB | 120 KB |
| Chart engine (Brotli) | 1,095 KB | 1,500 KB |
| The other 105 chart types (gzip) | 347 KB | no limit set |

The first three limits are checked on every push.

## 13. Security and privacy

- **View-only.** There is no code to place, change or cancel an order.
- API keys and the day's session are kept in the operating system's keychain, never in files, logs or the database.
- The broker password and second factor are typed on the broker's own page. The app never sees them.
- No telemetry and no hosted service.
- The desktop app has a content security policy listing the few addresses its page may reach.
- Update checks run only when asked, and updates must be signed.
- Imported and shared files are data; nothing in them is run. The exception is a shared HTML file, which is itself a web page with the viewer inside.

## 14. Testing and builds

| What is tested | How |
|---|---|
| Detail levels | Against brute-force highs and lows |
| Indicators | Against independent calculations; live against batch |
| Streaming | Eight simulated hours, trade by trade, checking memory and values |
| Options | Textbook values, put-call parity, and Greeks against finite differences |
| Profiles | Against a brute-force count |
| The 105 chart types | Every example at two sizes, plus odd data and options |
| Kite's live quotes | A local WebSocket server, including dropped connections |
| ClickHouse | The Parquet store's tests, against a stand-in server |
| App and widgets | 42 tests of series, live bars, Renko, plans, analyses, tables and widgets |

Every push runs on GitHub: format, lint and all tests on Linux, Windows and macOS; the optimised web build, npm packages, size limits, type checks and web tests; and a licence and security-advisory check. **All of them passed for commit `9eafe2a`.**

A second workflow builds installers and npm packages from a version tag. It has not been run.

## 15. Measured results

Conditions unless noted: a development build of the engine, in the browser pane of a desktop app, WebGPU on an integrated graphics chip, engine in a worker. "Engine" is processor time per frame; graphics card time is not included. p99 means 99% of frames were at least this fast.

| Test | Frame rate | Engine p50 | Engine p99 |
|---|---|---|---|
| 1,000,000 bars, fully zoomed out | 60 fps | 0.70 ms | 1.06 ms |
| 1,000,000 bars with 5 indicators, fully zoomed out | 60 fps, none dropped | 0.96 ms | 1.42 ms |
| 200,000 trades/s into 1,000,000 bars with 5 indicators | 60 fps, none dropped | 1.34 ms | 2.27 ms |
| **8 charts, each fed 200,000 trades/s** | 60 fps, none dropped | 1.39 ms | 2.24 ms |
| 1,000 drawings on screen (optimised build) | 60 fps | 1.92 ms | 2.39 ms |

In the 8-chart test the time was read on the active chart. The trades came from the replay generator, not from the internet.

| Other figure | Result |
|---|---|
| Loading 1.1 million bars from the store | 0.3 s |
| Listing 5,000 stored series | 0.18 s |
| Finding the drawing under the pointer among 1,000 | 0.02 ms |

### Against the targets

| Target | State |
|---|---|
| Pan and zoom over 1M bars, p99 under 4 ms | Engine time is well inside it; full frame time with the graphics card is not measured |
| 8 live charts with 3 panes each, p99 under 8 ms | Engine time was 2.24 ms on the active chart, but the charts had fewer panes than the target |
| 200,000 trades/s without dropped frames | Met, with generated trades |
| 1M bars from disk to first frame in under 150 ms | Not measured to the first frame; loading alone took longer in the test above |

### Against lightweight-charts

One clean run on one computer (2026-12-24, optimised build, Chrome 159, lightweight-charts 5.4.0). Method, conditions and limits are in [bench/RESULTS.md](../bench/RESULTS.md).

| Bars | Open: SpeedyCharts | Open: lightweight-charts | Page time per frame, p99 |
|---|---|---|---|
| 10,000 | 102 ms | **25 ms** | 0.42 against 1.97 ms |
| 100,000 | **84 ms** | 229 ms | 0.23 against 2.68 ms |
| 1,000,000 | **185 ms** | 3,322 ms | 0.17 against 12.06 ms |

SpeedyCharts also uses 1.5 to 2.5 ms (p99) in its worker. Both held 60 frames a second throughout. TradingView's website and its commercial library were not measured.

## 16. Where the code differs from the plan

| Plan | What was built | Why |
|---|---|---|
| DuckDB for bars | Parquet files through a pure-Rust library | DuckDB means a large C++ build or a downloaded library; the files can still be opened with DuckDB |
| One canvas per window | One worker and canvas per chart | Charts compute in parallel and idle ones cost nothing |
| Detail levels in steps of 4 | Steps of 2 | The drawn level is always close to the ideal width |
| A separate feed process for browsers | Browser sources run in the worker; brokers need the desktop app | Not needed so far |
| A general source interface and native feed hub | Each adapter has its own code | Two live sources didn't justify it yet |
| A `publish` command for shared charts | One HTML file that can go on any host | It does the same job |
| Text on the graphics card | Text on a 2D canvas | Fast enough so far |
| Old chunks dropped from graphics memory | All stay loaded | Not built; ten years of one-minute bars use about 45 MB |

## 17. Milestones

| Milestone | Result | State |
|---|---|---|
| M0 Foundation | Worker and main-thread hosts, both graphics backends, desktop shell | Built; bench run in the real desktop window open |
| M1 Candles that move | Million-bar chart, pan, zoom, axes | Built |
| M2 Zoomed out, many panes | Detail levels, scales, styles, panes, Renko | Built |
| M3 Live data | Trades to bars, Binance, replay, badges, the store | Built, without a native feed hub |
| M4 Indicators | 143 indicators, formulas, comparisons, patterns; no repainting | Built |
| M5 and M5b Drawing tools | 93 tools | Built; two small extras open |
| M6 The daily-use app | Layouts, watchlists, Kite, NSE, MCX, live Kite prices | Built; live Kite not tried in market hours |
| M7 Release 0.1 | Packages, installers, updater, docs | Released 2026-12-28: installers on GitHub, packages on npm |
| M8 and M8b Analyses, stories, sharing | Revisions, targets, GIF, video, shared files | Built, without a share server |
| M9 Web widgets | 7 widgets and a builder page | Built |
| M10 Options | Plans, chain, Greeks, plan on the chart | Built; live chain not tried in market hours |
| M11 Profiles | Volume and Market Profile | Built |
| M12 Order flow | Footprints, delta, order book, recording | Built, without paid tick vendors |
| After 0.1 | MCP server and 105 chart types | Built |

Work started on 2026-12-18; everything above was in place by 2026-12-24.

## 18. Not done and not tested

**Needs a real-world test**

- Kite login, live prices and option chains with a real account in market hours.
- Eight real internet streams at once.
- A real ClickHouse server, and a real MCX file.
- Installing by hand on Mac and Linux, and an update from one release to the next.
- The analyses folder in the desktop app.
- Moving the window between monitors with different scaling.
- The comparison bench on other computers.

**Needed for installers without operating system warnings**

- Code-signing certificates.

**Not built**

- Separate windows across monitors, and a fully native window.
- Paid Indian tick data, and more brokers.
- Alerts that work while the app is closed.
- Plugin indicators and Python bindings.
- A share server.
- Live updates in the 105 extra chart types, and 3D charts that turn with the mouse.
- Isosurface, 3D mesh, volume, streamtube, cone, Smith and carpet charts; street maps.
- Automatic recovery after a graphics driver reset in the packages: the app makes a lost chart again, but a page that embeds one is only told (`deviceLost` in its statistics).
- Automatic screenshot tests, and graphics card timing in the debug panel.
- Freeing graphics memory for old bars, and high-low envelopes for oscillators when zoomed far out.
- Pictures from the computer in drawings, and trading costs in position drawings.

## 19. Reference lists

Generated from the code.

### Indicators

| Id | Name | Settings and defaults | Drawn |
|---|---|---|---|
| `sma` | SMA | Period = 20 | over price |
| `ema` | EMA | Period = 20 | over price |
| `wma` | WMA | Period = 20 | over price |
| `bollinger` | Bollinger Bands | Period = 20, Std dev = 2 | over price |
| `donchian` | Donchian Channel | Period = 20 | over price |
| `keltner` | Keltner Channel | Period = 20, ATR multiple = 2, ATR period = 10 | over price |
| `vwap` | VWAP (session) | Session UTC offset (h) = 5.5 | over price |
| `supertrend` | Supertrend | ATR period = 10, Multiplier = 3 | over price |
| `rsi` | RSI | Period = 14 | own pane |
| `macd` | MACD | Fast = 12, Slow = 26, Signal = 9 | own pane |
| `stochastic` | Stochastic | %K = 14, %K smoothing = 3, %D = 3 | own pane |
| `atr` | ATR | Period = 14 | own pane |
| `adx` | ADX / DMI | Period = 14 | own pane |
| `regime` | Regime | Fast EMA = 20, Slow EMA = 50, ADX period = 14, Trend from ADX = 20 | own pane |
| `obv` | On-Balance Volume | no parameters | own pane |
| `volume_ma` | Volume MA | Period = 20 | own pane |
| `dema` | Double EMA | Period = 20 | over price |
| `tema` | Triple EMA | Period = 20 | over price |
| `t3` | T3 (Tillson) | Period = 5, Volume factor = 0.7 | over price |
| `trima` | Triangular MA | Period = 20 | over price |
| `hma` | Hull MA | Period = 20 | over price |
| `kama` | Kaufman Adaptive MA | Period = 10, Fast = 2, Slow = 30 | over price |
| `mama` | MESA Adaptive MA | Fast limit = 0.5, Slow limit = 0.05 | over price |
| `smma` | Smoothed MA (Wilder) | Period = 14 | over price |
| `vwma` | Volume-Weighted MA | Period = 20 | over price |
| `alma` | Arnaud Legoux MA | Period = 9, Offset = 0.85, Sigma = 6 | over price |
| `zlema` | Zero-Lag EMA | Period = 20 | over price |
| `linearreg` | Linear Regression (LSMA) | Period = 14 | over price |
| `tsf` | Time Series Forecast | Period = 14 | over price |
| `mcginley` | McGinley Dynamic | Period = 14 | over price |
| `vidya` | Variable Index Dynamic Average | Period = 14, Momentum period = 9 | over price |
| `frama` | Fractal Adaptive MA | Period = 16 | over price |
| `median_ma` | Moving Median | Period = 9 | over price |
| `ma_ribbon` | EMA Ribbon | First period = 10, Step = 10 | over price |
| `gmma` | Guppy Multiple MA | no parameters | over price |
| `sar` | Parabolic SAR | Step = 0.02, Maximum = 0.2 | over price |
| `ichimoku` | Ichimoku Cloud | Conversion = 9, Base = 26, Span B = 52, Displacement = 26 | over price |
| `alligator` | Williams Alligator | Jaw = 13, Teeth = 8, Lips = 5 | over price |
| `gator` | Gator Oscillator | Jaw = 13, Teeth = 8, Lips = 5 | own pane |
| `fractals` | Fractal Levels (Williams) | Bars each side = 2 | over price |
| `chandelier` | Chandelier Exit | Period = 22, ATR multiple = 3 | over price |
| `chande_kroll` | Chande Kroll Stop | ATR period = 10, ATR multiple = 1, Stop period = 9 | over price |
| `pivots` | Pivot Points | UTC offset (h) = 5.5, Previous: 1 day, 2 week, 3 month, 4 year = 1, 1 classic, 2 Fibonacci = 1 | over price |
| `aroon` | Aroon | Period = 14 | own pane |
| `aroonosc` | Aroon Oscillator | Period = 14 | own pane |
| `dx` | Directional Movement Index | Period = 14 | own pane |
| `adxr` | ADX Rating | Period = 14 | own pane |
| `plus_dm` | Plus Directional Movement | Period = 14 | own pane |
| `minus_dm` | Minus Directional Movement | Period = 14 | own pane |
| `vortex` | Vortex Indicator | Period = 14 | own pane |
| `mass` | Mass Index | Period = 25, EMA period = 9 | own pane |
| `chop` | Choppiness Index | Period = 14 | own pane |
| `efficiency` | Efficiency Ratio (Kaufman) | Period = 10 | own pane |
| `dpo` | Detrended Price Oscillator | Period = 21 | own pane |
| `envelope` | Envelope | Period = 20, Percent = 2.5 | over price |
| `accbands` | Acceleration Bands | Period = 20 | over price |
| `starc` | STARC Bands | Period = 6, ATR period = 15, ATR multiple = 2 | over price |
| `atr_bands` | ATR Bands | ATR period = 14, ATR multiple = 2 | over price |
| `linreg_channel` | Linear Regression Bands | Period = 100, Deviations = 2 | over price |
| `vwap_bands` | VWAP Bands | UTC offset (h) = 5.5, Per: 1 day, 2 week, 3 month, 4 year = 1, Deviations = 2 | over price |
| `midpoint` | Midpoint of Closes | Period = 14 | over price |
| `midprice` | Midpoint of High and Low | Period = 14 | over price |
| `percent_b` | Bollinger %B | Period = 20, Std dev = 2 | own pane |
| `bbw` | Bollinger Band Width | Period = 20, Std dev = 2 | own pane |
| `mom` | Momentum | Period = 10 | own pane |
| `roc` | Rate of Change % | Period = 10 | own pane |
| `rocp` | Rate of Change (fraction) | Period = 10 | own pane |
| `rocr` | Rate of Change (ratio) | Period = 10 | own pane |
| `rocr100` | Rate of Change (ratio × 100) | Period = 10 | own pane |
| `cci` | Commodity Channel Index | Period = 20 | own pane |
| `cmo` | Chande Momentum Oscillator | Period = 14 | own pane |
| `chandemo` | Chande Momentum (sums) | Period = 9 | own pane |
| `willr` | Williams %R | Period = 14 | own pane |
| `bop` | Balance of Power | Smoothing = 1 | own pane |
| `apo` | Absolute Price Oscillator | Fast = 12, Slow = 26 | own pane |
| `ppo` | Percentage Price Oscillator | Fast = 12, Slow = 26, Signal = 9 | own pane |
| `mfi` | Money Flow Index | Period = 14 | own pane |
| `stochf` | Fast Stochastic | %K = 5, %D = 3 | own pane |
| `stochrsi` | Stochastic RSI | RSI period = 14, Stochastic period = 14, %K smoothing = 3, %D = 3 | own pane |
| `smi` | Stochastic Momentum Index | Period = 10, Smoothing = 3, Signal = 10 | own pane |
| `trix` | TRIX | Period = 18, Signal = 9 | own pane |
| `tsi` | True Strength Index | Long = 25, Short = 13, Signal = 13 | own pane |
| `ultosc` | Ultimate Oscillator | Fast = 7, Middle = 14, Slow = 28 | own pane |
| `imi` | Intraday Momentum Index | Period = 14 | own pane |
| `ao` | Awesome Oscillator | Fast = 5, Slow = 34 | own pane |
| `ac` | Accelerator Oscillator | no parameters | own pane |
| `bull_bear` | Bull and Bear Power (Elder Ray) | Period = 13 | own pane |
| `rvgi` | Relative Vigor Index | Period = 10 | own pane |
| `kst` | Know Sure Thing | no parameters | own pane |
| `coppock` | Coppock Curve | WMA period = 10, Long = 14, Short = 11 | own pane |
| `connors_rsi` | Connors RSI | RSI period = 3, Streak period = 2, Rank period = 100 | own pane |
| `fisher` | Fisher Transform | Period = 9 | own pane |
| `wavetrend` | WaveTrend | Channel = 10, Average = 21 | own pane |
| `stc` | Schaff Trend Cycle | Fast = 23, Slow = 50, Cycle = 10 | own pane |
| `squeeze` | Squeeze Momentum | Period = 20, Std dev = 2, ATR multiple = 1.5 | own pane |
| `disparity` | Disparity Index | Period = 14 | own pane |
| `psy` | Psychological Line | Period = 12 | own pane |
| `qstick` | Qstick | Period = 14 | own pane |
| `ad` | Accumulation/Distribution | no parameters | own pane |
| `adosc` | Chaikin Oscillator | Fast = 3, Slow = 10 | own pane |
| `cmf` | Chaikin Money Flow | Period = 20 | own pane |
| `force` | Force Index (Elder) | Period = 13 | own pane |
| `eom` | Ease of Movement | Period = 14, Divisor = 10000 | own pane |
| `klinger` | Klinger Oscillator | Fast = 34, Slow = 55, Signal = 13 | own pane |
| `nvi` | Negative Volume Index | Average = 255 | own pane |
| `pvi` | Positive Volume Index | Average = 255 | own pane |
| `pvt` | Price Volume Trend | no parameters | own pane |
| `volume_osc` | Volume Oscillator % | Fast = 5, Slow = 10 | own pane |
| `vroc` | Volume Rate of Change % | Period = 14 | own pane |
| `rvol` | Relative Volume | Period = 20 | own pane |
| `turnover` | Turnover (price × volume) | Average = 20 | own pane |
| `natr` | Normalised ATR % | Period = 14 | own pane |
| `trange` | True Range | no parameters | own pane |
| `adr` | Average Daily Range | Period = 14 | own pane |
| `stddev` | Standard Deviation | Period = 20 | own pane |
| `hv` | Historical Volatility % | Period = 20, Bars in a year = 252 | own pane |
| `parkinson` | Parkinson Volatility % | Period = 20, Bars in a year = 252 | own pane |
| `garman_klass` | Garman-Klass Volatility % | Period = 20, Bars in a year = 252 | own pane |
| `rvi` | Relative Volatility Index | Std dev period = 10, Period = 14 | own pane |
| `ulcer` | Ulcer Index | Period = 14 | own pane |
| `chaikin_vol` | Chaikin Volatility % | Period = 10, Change over = 10 | own pane |
| `zscore` | Z-Score | Period = 20 | own pane |
| `var` | Variance | Period = 20 | own pane |
| `avgdev` | Average Deviation | Period = 14 | own pane |
| `linearreg_slope` | Linear Regression Slope | Period = 14 | own pane |
| `linearreg_angle` | Linear Regression Angle | Period = 14 | own pane |
| `linearreg_intercept` | Linear Regression Intercept | Period = 14 | over price |
| `r_squared` | R-Squared | Period = 14 | own pane |
| `percent_rank` | Percent Rank | Period = 100 | own pane |
| `log_return` | Log Return % | Bars = 1 | own pane |
| `drawdown` | Drawdown % | no parameters | own pane |
| `sharpe` | Rolling Sharpe Ratio | Period = 63, Bars in a year = 252 | own pane |
| `autocorrelation` | Autocorrelation of Returns | Period = 50, Lag = 1 | own pane |
| `ht_trendline` | Hilbert Trendline | no parameters | over price |
| `ht_dcperiod` | Dominant Cycle Period | no parameters | own pane |
| `ht_dcphase` | Dominant Cycle Phase | no parameters | own pane |
| `ht_phasor` | Hilbert Phasor | no parameters | own pane |
| `ht_sine` | Hilbert Sine Wave | no parameters | own pane |
| `ht_trendmode` | Trend or Cycle (Hilbert) | no parameters | own pane |
| `avgprice` | Average Price (OHLC/4) | no parameters | over price |
| `medprice` | Median Price (HL/2) | no parameters | over price |
| `typprice` | Typical Price (HLC/3) | no parameters | over price |
| `wclprice` | Weighted Close | no parameters | over price |

### Drawing tools

| Group | Tools |
|---|---|
| Lines & channels (13) | Trend line, Ray, Info line, Extended line, Trend angle, Horizontal line, Horizontal ray, Vertical line, Cross line, Parallel channel, Regression trend, Flat top/bottom, Disjoint channel |
| Pitchforks (4) | Pitchfork, Schiff pitchfork, Modified Schiff pitchfork, Inside pitchfork |
| Fibonacci & Gann (15) | Fib retracement, Trend-based fib extension, Fib channel, Fib time zone, Trend-based fib time, Fib speed resistance fan, Fib speed resistance arcs, Fib circles, Fib spiral, Fib wedge, Pitchfan, Gann box, Gann square, Gann square fixed, Gann fan |
| Patterns, waves & cycles (14) | XABCD pattern, Cypher pattern, ABCD pattern, Triangle pattern, Three drives, Head and shoulders, Elliott impulse wave (1-2-3-4-5), Elliott correction wave (A-B-C), Elliott triangle wave (A-B-C-D-E), Elliott double combo (W-X-Y), Elliott triple combo (W-X-Y-X-Z), Cyclic lines, Time cycles, Sine line |
| Forecasting & volume (12) | Long position, Short position, Position forecast, Projection path, Anchored VWAP, Fixed range volume profile, Anchored volume profile, Bars pattern, Ghost feed, Sector, Supply zone, Demand zone |
| Options markers (8) | Long call, Short put, Long put, Short call, Straddle overlay, Strangle overlay, Iron condor overlay, Vertical spread |
| Brushes, arrows & shapes (13) | Brush, Highlighter, Arrow, Arrow marker, Arrow mark up (buy), Arrow mark down (sell), Rectangle, Rotated rectangle, Circle, Ellipse, Triangle, Polyline, Arc |
| Annotations (11) | Text, Callout, Note, Comment, Price label, Price note, Pin, Signpost, Flag mark, Table, Idea / bookmark |
| Measurers (3) | Price range, Date range, Date and price range |

### The 105 other chart types

**Lines and areas**

| Type | Shows | Reads |
|---|---|---|
| `line` | Values along an order or over time. | x, y (one or more), or y + series; options smooth, points, log |
| `spline` | A line rounded through its points. | the same as line |
| `step` | Values that hold until they change. | the same as line |
| `area` | Lines filled to zero. | the same as line |
| `stacked_area` | Parts that add up to a total over time. | the same as line, values of zero or more |
| `percent_area` | Shares of the total over time. | the same as line, values of zero or more |
| `stream` | Stacked parts around a middle line. | the same as line, values of zero or more |
| `range_area` | A band between a low and a high. | x, low, high, optional y |
| `sparklines` | A small line per column or symbol, with its last value and change. | columns of numbers, or price bars |

**Bars**

| Type | Shows | Reads |
|---|---|---|
| `bar` | Amounts by category, side by side. | x, y (one or more), or y + series; options horizontal, sort (desc\|asc) |
| `stacked_bar` | Amounts by category, split into parts. | the same as bar |
| `percent_bar` | Shares by category. | the same as bar |
| `combo` | Bars for the first column, lines for the others on their own scale. | x, two or more y |
| `range_bar` | From a low to a high per category. | x, low, high; option horizontal |
| `waterfall` | How gains and losses lead from one total to the next. | x, y, optional total (true on totals) |
| `pareto` | Causes from most to least, with the share they add up to. | x, y |
| `lollipop` | Bars as dots on sticks. | x, y; options horizontal, sort |
| `dumbbell` | The gap between two values per category. | x, two or more y |
| `slope` | Change between a few moments, named at the end. | x, y + series, or several y |
| `bump` | Rank over time. | x, y + series, or several y |
| `marimekko` | Shares whose widths are shares too. | x, several y, or y + series |
| `bullet` | A measure against its target. | label, value, optional target and max |
| `gantt` | Tasks over time. | label, start, end, optional series and progress |

**Shares**

| Type | Shows | Reads |
|---|---|---|
| `pie` | Shares of a whole. | label, value |
| `donut` | A pie with the total in the middle. | label, value; option hole (0-1) |
| `rose` | Equal slices whose areas show the values. | label, value |
| `waffle` | A hundred squares shared out. | label, value; option dots |
| `funnel` | How many remain at each stage. | label, value, in order |
| `pyramid` | Levels from the fewest to the most. | label, value |
| `venn` | What two or three sets share. | label (overlaps as "A&B"), value |

**Round**

| Type | Shows | Reads |
|---|---|---|
| `radar` | Several measures of a few things. | x (measure), several y, or y + series; option max |
| `polar_bar` | Amounts by direction, stacked by series. | x (direction), one or more y |
| `radial_bar` | Bars bent into rings. | label, value; option max |
| `polar_scatter` | Points by angle and distance. | x (degrees), y (distance); option line |
| `gauge` | One number on a dial. | value (option or last row); options min, max, unit, plain |
| `liquid` | One share as the level in a glass. | value (option or last row); option max |
| `ternary` | Three shares that add up to a whole. | three number columns, optional label |

**Points**

| Type | Shows | Reads |
|---|---|---|
| `scatter` | How two measures relate. | x, y, optional series and label; options trend, xSplit, ySplit (quadrants) |
| `bubble` | A scatter whose dots have sizes. | x, y, size, optional series and label |
| `connected_scatter` | How two measures moved together, in order. | x, y |
| `error_bars` | Values with their uncertainty. | x, y, error |
| `hexbin` | Where many points crowd, in hexagons. | x, y; option radius (pixels) |
| `histogram2d` | Counts of points over a grid. | x, y; option bins |
| `contour` | Lines of equal density, or of equal value over a grid. | x, y; with value: a full grid; option levels |
| `splom` | Every pair of measures. | two to eight number columns, optional series |
| `parallel` | Many measures per row, one line each. | several number columns, optional series and label |
| `vector` | Directions and strengths. | x, y, u, v |
| `voronoi` | The area nearest to each point. | x, y (at most 600 rows) |

**Distributions**

| Type | Shows | Reads |
|---|---|---|
| `histogram` | How often values fall in each range. | value, optional series; or several y; option bins |
| `density` | A smooth histogram. | value, optional series |
| `ecdf` | The share of values up to each point. | value, optional series |
| `box` | Median, middle half, reach and outliers. | value, optional series; option horizontal |
| `violin` | A box plot with its density. | value, optional series; option horizontal |
| `strip` | Every value as a dot. | value, optional series; option horizontal |
| `beeswarm` | Every value as a dot, without overlap. | value, optional series; option horizontal |
| `ridgeline` | Densities of many groups, one above the other. | value, series |
| `qq` | How far values are from a normal distribution. | value, optional series |

**Grids**

| Type | Shows | Reads |
|---|---|---|
| `heatmap` | Colour for the value of each pair. | x, y, value; or x and several number columns |
| `calendar` | A value for every day of the year. | x (date), value |
| `correlation` | How strongly columns move together. | two or more number columns |
| `table` | The rows, with bars behind numbers. | any columns |
| `kpi` | Large numbers with their change. | label, value, optional previous |

**Hierarchies**

| Type | Shows | Reads |
|---|---|---|
| `treemap` | Nested parts as rectangles. | levels (outer to inner) or label + parent; value; option tint (a column that colours, falling to rising) |
| `sunburst` | Nested parts as rings. | the same as treemap |
| `icicle` | Nested parts as rows. | the same as treemap |
| `circle_packing` | Nested parts as circles. | the same as treemap |
| `tree` | What belongs to what. | label + parent, or levels |
| `dendrogram` | A tree with square branches. | label + parent, or levels |
| `org` | Who reports to whom. | label + parent, or levels |

**Links**

| Type | Shows | Reads |
|---|---|---|
| `sankey` | Where amounts flow. | source, target, value |
| `chord` | Flows between things, around a circle. | source, target, value |
| `arc` | Links as arcs over a line. | source, target, optional value |
| `network` | What is linked to what. | source, target, optional value (at most 400 names) |
| `parallel_sets` | How groups divide across categories. | levels (two or more text columns), optional value |
| `word_cloud` | Words sized by weight. | label, value |

**3D**

| Type | Shows | Reads |
|---|---|---|
| `surface` | Heights over a grid. | x, y, value (a full grid); options rotate, tilt (degrees) |
| `scatter3d` | Points by three measures. | x, y, z, optional series and label; options rotate, tilt |
| `bar3d` | Amounts by two categories. | x, several y, or y + series; options rotate, tilt |

**Maps**

| Type | Shows | Reads |
|---|---|---|
| `choropleth` | Areas coloured by value. | label, value; geo (a GeoJSON FeatureCollection); option key (the property with the names) |
| `point_map` | Places, and routes with toLon and toLat. | lon, lat, optional size, label, toLon, toLat; option geo |

**Price**

| Type | Shows | Reads |
|---|---|---|
| `candlestick` | Open, high, low and close per bar. | price bars; option hollow |
| `ohlc` | Bars with ticks for open and close. | price bars |
| `high_low` | Each bar's reach. | price bars |
| `price_columns` | Closes as columns, coloured by change. | price bars |
| `heikin_ashi` | Averaged candles that show trends. | price bars |
| `equivolume` | Bars as wide as their volume. | price bars with volume |
| `renko` | Bricks of equal size, without time. | price bars; option box |
| `line_break` | A new line only past the last ones. | price bars; option lines (3) |
| `kagi` | A line that turns after a set reversal. | price bars; options reversal or percent |
| `point_figure` | Columns of X and O. | price bars; options box, reversal (3) |
| `range_bars` | Bars that each cover the same distance. | price bars; option range |
| `comparison` | Symbols from the same start, in percent. | price bars of one or more symbols |
| `ratio` | The first symbol's price over the second's. | price bars of two symbols |
| `spread` | The first price less a multiple of the second. | price bars of two symbols; option hedge |
| `rolling_correlation` | How closely returns followed the last symbol's. | price bars of two or more symbols; option window |
| `rolling_beta` | How strongly returns followed the last symbol's. | price bars of two or more symbols; option window |
| `volatility` | How much returns varied, over a moving window. | price bars; option window |
| `drawdown` | How far below the high so far. | price bars of one or more symbols |
| `returns_histogram` | How often each size of return came. | price bars; option bins |
| `seasonality` | Each month's return, by year. | price bars |
| `symbol_correlation` | How closely symbols' returns move together. | price bars of two or more symbols |
| `risk_return` | Each symbol's yearly volatility and return. | price bars of two or more symbols |
| `efficient_frontier` | Random mixes of the symbols, by risk and return. | price bars of two or more symbols; options riskFree (%), seed |
| `monte_carlo` | Paths from past returns in random order. | price bars; options steps (60), paths (1000), seed |
| `market_map` | Symbols by traded value and change. | price bars of several symbols; option bars (1) |
