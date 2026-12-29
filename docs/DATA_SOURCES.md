# Adding a data source

Four ways, from least to most work.

## 1. An API, by its address

In the desktop app, choose Data… → **Yahoo and other APIs** → Add an API. No programming is needed.

**Ready made:** Yahoo Finance (no key), Twelve Data, Alpha Vantage, EODHD, Massive (was Polygon.io) and Tiingo. Type your key, press **Try it**, then **Save**. Yahoo offers its data unofficially, for personal use, and can stop it at any time. For every service, its terms say what you may do with the prices.

**Another one:** copy an example request from the service's documentation, and put these where they go:

| Write | For |
|---|---|
| `{symbol}` | The symbol you type |
| `{interval}` | The API's name for the timeframe, from the table on the screen: `1day` for `1d` |
| `{from}`, `{to}` | The first and last day, written as you choose under "Dates are written" |
| `{key}` | Your API key. It can go in a header instead: `Authorization: Bearer {key}` |

```
https://api.example.com/candles?symbol={symbol}&interval={interval}&from={from}&to={to}&apikey={key}
```

- **Try it** shows the newest bars as SpeedyCharts read them. Compare them with the service's own chart before you save.
- **The answer** can be JSON or CSV. SpeedyCharts finds the time, open, high, low, close and volume in the usual layouts. If it can't, turn off "Find the bars in the answer automatically" and name them, with `/` between the levels: `data/candles`.
- **Limits:** set the days one request may ask for, how far back the API goes, and the requests a minute. Long histories are then fetched in parts.
- **Keys** are kept in the operating system's keychain, never in files. A key is sent only to the site it was typed for: after changing the address to another site, type it again. Addresses must use `https://`, except on your own computer.
- **Not live:** bars are stored on your computer. "Update all" fetches what is new.

An API that needs a login page, a signed request or several requests for one answer needs an adapter (below).

## 2. Import files

The store tool reads CSV and Parquet with common column names, and finds the timeframe itself:

```sh
cargo run -p speedycharts-store --release -- import my_bars.csv --instrument "NIFTY 50" --exchange NSE --utc-offset 19800 --store data/store
```

`list` shows what is stored, `info <source> <instrument> <timeframe>` its gaps. Anything that can write such a file is a data source.

The store itself is plain Parquet, one file per series and year, so pandas, Polars or DuckDB can read it. Write through the tool, so that files stay sorted and labelled.

## 3. In a web page

- For a chart in your own application, load the bars yourself and call `setBars`, then `updateLive`: [Embedding](EMBEDDING.md).
- For the web widgets, answer two requests, or write a provider: [Widgets](WIDGETS.md#your-own-data).

## 4. An adapter in the desktop app

Adapters are in `crates/speedycharts-adapters`. One that downloads history collects bars in a `Batch` and writes them to the store; charts, search and the MCP server then find them there.

```rust
use crate::{Batch, Result, USER_AGENT};
use speedycharts_store::{BarStore, SeriesMeta};

/// Daily bars of `symbol` into the store. Returns how many.
pub fn import(store: &dyn BarStore, symbol: &str) -> Result<usize> {
    let rows: Vec<(i64, [f64; 5])> = download(symbol)?; // UTC seconds; open, high, low, close, volume
    let mut batch = Batch::default();
    for (time, ohlcv) in rows {
        batch.push(symbol, time, ohlcv);
    }
    let meta = SeriesMeta { exchange: "NYSE".into(), utc_offset_secs: -18_000 };
    let (_series, bars) = batch.write(store, "mysource", "1d", &meta)?;
    Ok(bars)
}
```

What an adapter must do:

- **Times** are UTC seconds of the bar's start. Daily bars are stamped 00:00 UTC of the trading date.
- **Prices as the source has them.** Say in the module's documentation whether they are adjusted for splits.
- **Keys and tokens** go through `secrets` (the operating system's keychain), never into files or logs. Never automate a password or a one-time code.
- **Keep to the source's rate limits and terms**, and send `USER_AGENT`.
- **Market data only.** SpeedyCharts doesn't place orders.
- **Test with saved, made-up answers**, not with the network, and don't commit real market data.

`nse.rs` is the simplest complete example. `kite.rs` has a login, rate limits and long histories; `ticker.rs` has live quotes. To reach the desktop app, add a command in `apps/desktop/src-tauri/src/sources.rs` and a tab in `packages/app/src/DataSources.tsx`; for the command line, `speedycharts-data`.

## Keeping bars in ClickHouse

Bars are kept in Parquet files, and nothing else is needed. If you already run a ClickHouse server, SpeedyCharts can keep them there instead. Make a database for it, then set these in the environment SpeedyCharts starts from:

| Variable | Value |
|---|---|
| `SPEEDYCHARTS_CLICKHOUSE` | The server and database, such as `http://localhost:8123/speedycharts` |
| `CLICKHOUSE_USER`, `CLICKHOUSE_PASSWORD` | Who to sign in as. Give this user rights to that database only |

SpeedyCharts doesn't save the password. Use `https://` for a server on another computer. The desktop app, `speedycharts-data` and the MCP server then use ClickHouse; `speedycharts-store` always works on files, and drawings, layouts and settings stay in SQLite. To copy what you have:

```sh
cargo run -p speedycharts-store-clickhouse --release -- copy --store data/store
```
