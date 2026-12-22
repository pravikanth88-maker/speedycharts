# Adding a data source

Three ways, from least to most work.

## 1. Import files

The store tool reads CSV and Parquet with common column names, and finds the timeframe itself:

```sh
cargo run -p speedycharts-store --release -- import my_bars.csv --instrument "NIFTY 50" --exchange NSE --utc-offset 19800 --store data/store
```

`list` shows what is stored, `info <source> <instrument> <timeframe>` its gaps. Anything that can write such a file is a data source.

The store itself is plain Parquet, one file per series and year, so pandas, Polars or DuckDB can read it. Write through the tool, so that files stay sorted and labelled.

## 2. In a web page

- For a chart in your own application, load the bars yourself and call `setBars`, then `updateLive`: [Embedding](EMBEDDING.md).
- For the web widgets, answer two requests, or write a provider: [Widgets](WIDGETS.md#your-own-data).

## 3. An adapter in the desktop app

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
