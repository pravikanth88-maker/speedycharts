//! Fetch market data into the local store.
//!
//!   speedycharts-data nse equities|futures FROM [TO]   NSE bhavcopy, downloaded
//!   speedycharts-data nse-files <files...>             NSE bhavcopy files you have
//!   speedycharts-data mcx-files <files...>             MCX bhavcopy files from mcxindia.com
//!   speedycharts-data kite status
//!   speedycharts-data kite login [--redirect URL]      opens Kite's login page
//!   speedycharts-data kite fetch EXCHANGE:SYMBOL TIMEFRAME FROM [TO]
//!   speedycharts-data kite logout [--forget-keys]
//!
//! Dates are YYYY-MM-DD. The Kite API key and secret are added from the desktop app
//! (Data → Kite) and kept in the OS keychain. `--store DIR` overrides the store folder.

use chrono::NaiveDate;
use speedycharts_adapters::{kite, mcx, nse};
use speedycharts_store::{ParquetBarStore, default_root};
use std::process::ExitCode;

const USAGE: &str = "usage:
  speedycharts-data nse equities|futures FROM [TO]
  speedycharts-data nse-files <files...>
  speedycharts-data mcx-files <files...>
  speedycharts-data kite status | login [--redirect URL] | logout [--forget-keys]
  speedycharts-data kite fetch EXCHANGE:SYMBOL TIMEFRAME FROM [TO]
  speedycharts-data kite-files TIMEFRAME <files or folders...>   saved Kite replies (.json, .json.gz)
options: --store DIR";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn date(s: Option<&String>) -> Result<NaiveDate, String> {
    let s = s.ok_or(USAGE)?;
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("bad date {s} (use YYYY-MM-DD)"))
}

fn today() -> NaiveDate {
    (chrono::Utc::now() + chrono::Duration::seconds(speedycharts_adapters::IST)).date_naive()
}

fn run(args: Vec<String>) -> Result<(), String> {
    let mut pos = Vec::new();
    let (mut store_dir, mut redirect, mut forget) = (None, None, false);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--store" => store_dir = it.next(),
            "--redirect" => redirect = it.next(),
            "--forget-keys" => forget = true,
            _ => pos.push(a),
        }
    }
    let store = ParquetBarStore::new(store_dir.map_or_else(default_root, Into::into));
    let e = |e: speedycharts_adapters::Error| e.0;
    match pos.first().map(String::as_str) {
        Some("nse") => {
            let seg = pos
                .get(1)
                .and_then(|s| nse::Segment::parse(s))
                .ok_or(USAGE)?;
            let from = date(pos.get(2))?;
            let to = if pos.len() > 3 {
                date(pos.get(3))?
            } else {
                today()
            };
            let s = nse::import_range(&store, seg, from, to, |d, i, n| {
                if i % 20 == 0 {
                    eprintln!("  {d} ({i}/{n})");
                }
            })
            .map_err(e)?;
            println!(
                "{} weekdays, {} files, {} series, {} bars into {}",
                s.days,
                s.files,
                s.series,
                s.bars,
                seg.source()
            );
            for (d, why) in &s.errors {
                println!("  failed {d}: {why}");
            }
            Ok(())
        }
        Some(cmd @ ("nse-files" | "mcx-files")) => {
            let files = pos[1..]
                .iter()
                .map(|p| std::fs::read(p).map_err(|err| format!("{p}: {err}")))
                .collect::<Result<Vec<_>, _>>()?;
            if files.is_empty() {
                return Err(USAGE.into());
            }
            if cmd == "nse-files" {
                let s = nse::import_files(&store, &files).map_err(e)?;
                println!("{} files, {} series, {} bars", s.files, s.series, s.bars);
            } else {
                let (f, s, b) = mcx::import_files(&store, &files).map_err(e)?;
                println!("{f} files, {s} series, {b} bars into mcx");
            }
            Ok(())
        }
        Some("kite-files") => {
            let tf = pos.get(1).ok_or(USAGE)?.clone();
            let mut files = Vec::new();
            fn walk(p: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
                if p.is_dir() {
                    let mut v: Vec<_> = std::fs::read_dir(p)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .collect();
                    v.sort();
                    for q in v {
                        walk(&q, out);
                    }
                } else if p.to_string_lossy().ends_with(".json")
                    || p.to_string_lossy().ends_with(".json.gz")
                {
                    out.push(p.to_path_buf());
                }
            }
            for p in &pos[2..] {
                walk(std::path::Path::new(p), &mut files);
            }
            if files.is_empty() {
                return Err("no .json or .json.gz files found".into());
            }
            eprintln!("{} files", files.len());
            let t0 = std::time::Instant::now();
            let r = kite::import_archive(&store, &files, &tf, &|d, n, sym, bars| {
                eprintln!(
                    "  [{d:>3}/{n}] {sym:<14} {bars:>9} bars  {:.0}s",
                    t0.elapsed().as_secs_f64()
                );
            });
            println!(
                "{} instruments, {} files, {} bars into kite/*/{tf} in {:.0}s",
                r.instruments,
                r.files,
                r.bars,
                t0.elapsed().as_secs_f64()
            );
            for (f, why) in r.errors.iter().take(20) {
                println!("  failed {f}: {why}");
            }
            if r.errors.len() > 20 {
                println!("  ... and {} more", r.errors.len() - 20);
            }
            Ok(())
        }
        Some("kite") => match pos.get(1).map(String::as_str) {
            Some("status") => {
                let s = kite::status().map_err(e)?;
                println!(
                    "API key: {}; session: {}",
                    if s.has_keys { "saved" } else { "not added" },
                    if s.logged_in {
                        format!("logged in as {}", s.user_id)
                    } else {
                        "not logged in today".into()
                    }
                );
                Ok(())
            }
            Some("login") => {
                let url = redirect.as_deref().unwrap_or(kite::DEFAULT_REDIRECT);
                println!("Opening Kite's login page; waiting for its redirect to {url} ...");
                let s = kite::login(url, &|| false).map_err(e)?;
                println!("Logged in as {}.", s.user_id);
                Ok(())
            }
            Some("logout") => kite::logout(forget).map_err(e),
            Some("fetch") => {
                let (exch, sym) = pos
                    .get(2)
                    .and_then(|s| s.split_once(':'))
                    .ok_or("name the instrument as EXCHANGE:SYMBOL, e.g. NSE:RELIANCE")?;
                let tf = pos.get(3).ok_or(USAGE)?;
                let from = date(pos.get(4))?;
                let to = if pos.len() > 5 {
                    date(pos.get(5))?
                } else {
                    today()
                };
                let mut client = kite::Client::from_keychain().map_err(e)?;
                let list = client.instruments().map_err(e)?;
                let inst = list
                    .iter()
                    .find(|i| i.exchange == exch && i.symbol == sym)
                    .ok_or(format!("Kite has no {exch}:{sym} today"))?;
                let (n, total) =
                    kite::fetch_into(&store, &mut client, inst, tf, from, to, &mut |a, b| {
                        eprintln!("  {a} .. {b}")
                    })
                    .map_err(e)?;
                println!("{n} bars fetched; kite/{sym} now has {total}");
                Ok(())
            }
            _ => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    }
}
