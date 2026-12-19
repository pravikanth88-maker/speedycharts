//! Import and inspect the local store.
//!
//!   speedycharts-store import <files…> [--source S] [--instrument I] [--timeframe TF]
//!                                      [--exchange E] [--utc-offset SECS]
//!   speedycharts-store list
//!   speedycharts-store info <source> <instrument> <timeframe>
//!   speedycharts-store list --json                     every series, as JSON (for the dev server)
//!   speedycharts-store dump <source> <instrument> <timeframe>
//!       the bars on stdout: u64 count, then six f64 columns (time, open, high,
//!       low, close, volume), little-endian; the desktop app's format
//!
//! The store is at `SPEEDYCHARTS_STORE`, or `<repo>/data/store` in development builds,
//! or the user's data folder (`--store DIR` overrides).

use speedycharts_feed::{Interval, Session, gaps};
use speedycharts_model::time::Date;
use speedycharts_store::import::{ImportOptions, import_file};
use speedycharts_store::{BarStore, ParquetBarStore, SeriesKey, default_root};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage:
  speedycharts-store import <files...> [--source S] [--instrument I] [--timeframe TF] [--exchange E] [--utc-offset SECS]
  speedycharts-store list
  speedycharts-store info <source> <instrument> <timeframe>
  speedycharts-store list --json
  speedycharts-store dump <source> <instrument> <timeframe>
options: --store DIR (default: SPEEDYCHARTS_STORE, or data/store in dev builds)";

fn run(args: Vec<String>) -> Result<(), String> {
    let mut opts = std::collections::HashMap::new();
    let mut pos = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--json" {
            opts.insert("json".to_string(), String::new());
        } else if let Some(k) = a.strip_prefix("--") {
            let v = it.next().ok_or(format!("--{k} needs a value"))?;
            opts.insert(k.to_string(), v);
        } else {
            pos.push(a);
        }
    }
    let root = opts
        .get("store")
        .map(PathBuf::from)
        .unwrap_or_else(default_root);
    let store = ParquetBarStore::new(&root);
    let (cmd, rest) = pos.split_first().ok_or(USAGE)?;
    match cmd.as_str() {
        "import" => {
            if rest.is_empty() {
                return Err(USAGE.into());
            }
            let offset: Option<i64> = opts
                .get("utc-offset")
                .map(|v| v.parse().map_err(|_| "--utc-offset is seconds, e.g. 19800"))
                .transpose()?;
            for file in rest {
                let path = PathBuf::from(file);
                let im = import_file(
                    &path,
                    ImportOptions {
                        utc_offset_secs: offset.unwrap_or(0),
                    },
                )
                .map_err(|e| e.to_string())?;
                let stem = path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let key = SeriesKey::new(
                    opts.get("source")
                        .or(im.source.as_ref())
                        .map_or("import", |s| s.as_str()),
                    opts.get("instrument")
                        .or(im.symbol.as_ref())
                        .unwrap_or(&stem),
                    opts.get("timeframe")
                        .or(im.timeframe.as_ref())
                        .ok_or(format!("{file}: give --timeframe (too few bars to tell)"))?,
                );
                let mut meta = im.meta.clone();
                if let Some(e) = opts.get("exchange") {
                    meta.exchange = e.clone();
                }
                if let Some(o) = offset {
                    meta.utc_offset_secs = o;
                }
                let total = store
                    .write(&key, &meta, &im.bars)
                    .map_err(|e| e.to_string())?;
                println!(
                    "{file}: {} bars into {}/{}/{} ({} in the series){}{}",
                    im.bars.len(),
                    key.source,
                    key.instrument,
                    key.timeframe,
                    total,
                    if im.skipped > 0 {
                        format!(", {} unreadable rows skipped", im.skipped)
                    } else {
                        String::new()
                    },
                    if im.duplicates > 0 {
                        format!(", {} duplicate times dropped", im.duplicates)
                    } else {
                        String::new()
                    },
                );
            }
            Ok(())
        }
        "list" if opts.contains_key("json") => {
            let list = store.list().map_err(|e| e.to_string())?;
            let v: Vec<serde_json::Value> = list
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "source": s.key.source,
                        "instrument": s.key.instrument,
                        "timeframe": s.key.timeframe,
                        "exchange": s.meta.exchange,
                        "utcOffsetSecs": s.meta.utc_offset_secs,
                        "bars": s.bars,
                        "first": s.first,
                        "last": s.last,
                    })
                })
                .collect();
            println!("{}", serde_json::Value::Array(v));
            Ok(())
        }
        "dump" => {
            use std::io::Write;
            let [src, inst, tf] = rest else {
                return Err(USAGE.into());
            };
            let b = store
                .read(&SeriesKey::new(src, inst, tf), None, None)
                .map_err(|e| e.to_string())?;
            let n = b.len();
            let mut out = Vec::with_capacity(8 + n * 48);
            out.extend_from_slice(&(n as u64).to_le_bytes());
            for t in &b.time {
                out.extend_from_slice(&(*t as f64).to_le_bytes());
            }
            for col in [&b.open, &b.high, &b.low, &b.close, &b.volume] {
                for x in col.iter() {
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
            std::io::stdout()
                .lock()
                .write_all(&out)
                .map_err(|e| e.to_string())
        }
        "list" => {
            let list = store.list().map_err(|e| e.to_string())?;
            if list.is_empty() {
                println!("(empty store at {})", root.display());
            }
            for s in list {
                println!(
                    "{:<10} {:<24} {:<4} {:>10} bars  {} .. {}  {}",
                    s.key.source,
                    s.key.instrument,
                    s.key.timeframe,
                    s.bars,
                    day(s.first, s.meta.utc_offset_secs),
                    day(s.last, s.meta.utc_offset_secs),
                    s.meta.exchange
                );
            }
            Ok(())
        }
        "info" => {
            let [src, inst, tf] = rest else {
                return Err(USAGE.into());
            };
            let key = SeriesKey::new(src, inst, tf);
            let meta = store.meta(&key).map_err(|e| e.to_string())?;
            let bars = store.read(&key, None, None).map_err(|e| e.to_string())?;
            println!(
                "{} bars, exchange {:?}, UTC offset {} s",
                bars.len(),
                meta.exchange,
                meta.utc_offset_secs
            );
            if let Some(iv) = Interval::parse(tf) {
                let session =
                    if meta.exchange == "NSE" && iv.fixed_secs().is_some_and(|s| s < 86_400) {
                        Session::nse()
                    } else {
                        Session {
                            weekdays: if meta.exchange == "NSE" {
                                Session::nse().weekdays
                            } else {
                                [true; 7]
                            },
                            ..Session::always(meta.utc_offset_secs)
                        }
                    };
                let g = gaps(&bars, iv, &session);
                let missing: usize = g.iter().map(|x| x.missing).sum();
                println!(
                    "{} gaps, {missing} missing bars (holidays count as gaps)",
                    g.len()
                );
                let mut big: Vec<_> = g.iter().collect();
                big.sort_by_key(|x| std::cmp::Reverse(x.missing));
                for x in big.into_iter().take(10) {
                    println!(
                        "  {} .. {}: {} missing",
                        day(x.from, meta.utc_offset_secs),
                        day(x.to, meta.utc_offset_secs),
                        x.missing
                    );
                }
            }
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn day(t: i64, offset: i64) -> String {
    let d = Date::from_unix(t, offset);
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}
