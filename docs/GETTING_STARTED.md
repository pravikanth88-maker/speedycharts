# Getting started

## Install

Download the installer for Windows (`.msi`), macOS (`.dmg`) or Linux (`.AppImage`) from the [releases page](https://github.com/pravikanth88-maker/speedycharts/releases/latest). Your system warns about an unknown developer the first time ([why, and what to do](../README.md#download)).

Or [run it from the source](../README.md#run-it-locally):

```sh
pnpm install
pnpm desktop
```

`pnpm dev` starts the same app in the browser, without the parts that need the desktop: Yahoo and other APIs, Kite, exchange files, recordings, the screener.

## First chart

- **Without any data:** press Ctrl+K, type `BTCUSDT` and choose a Binance entry. History and live trades come from Binance's public market data; no account is needed.
- **Yahoo Finance (desktop):** Data… → Yahoo and other APIs → Add an API → Yahoo Finance. Type a symbol as Yahoo writes it: `AAPL`, `RELIANCE.NS`, `^NSEI`. No key is needed; the data is for personal use.
- **Another price service (desktop):** the same screen takes your own API key, and [any API that returns candles](DATA_SOURCES.md#1-an-api-by-its-address).
- **NSE daily prices (desktop):** Data… → NSE, choose the dates, download. These are the exchange's own end-of-day files.
- **Zerodha Kite (desktop):** Data… → Kite. You need your own Kite Connect app: enter its key and secret, then log in on Zerodha's page. Keys are kept in the operating system's keychain. SpeedyCharts only reads prices; it can't place orders.
- **Your own files:** see [Adding a data source](DATA_SOURCES.md).

Then type a symbol's name anywhere on the chart to switch to it.

## Finding your way

| To | Do |
|---|---|
| Pan, zoom | Drag, wheel; or the arrow keys, Home and End |
| Stretch the price scale | Drag the price axis; double-click to reset |
| Run any command | Ctrl+K |
| Draw | Pick a tool on the left; Escape stops, Ctrl+Z undoes |
| Right-click menu | On the chart or a drawing |
| See several charts | Layouts |
| Find symbols by a condition | Alt+S: the [screener](SCREENER.md) (desktop) |
| Go back in time | Alt+R starts a bar replay |
| Keep an analysis | Analyses: saved with its history, tracked against later prices |
| Share one | Export → a single HTML file, picture, GIF or video |

The badge at the top of a chart says whether its data is live, delayed, replayed or stale. "Data health" marks gaps and suspect bars.

Everything stays on your computer: bars as Parquet files, the rest in one SQLite file, both in your user data folder.
