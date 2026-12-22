//! Copy the local bar store into ClickHouse, and look at what is there.

use speedycharts_store::{BarStore, ParquetBarStore, default_root};
use speedycharts_store_clickhouse::{ClickHouseBarStore, copy_all};
use std::process::ExitCode;

const USAGE: &str = "usage:
  speedycharts-clickhouse copy [--store DIR]   copy the Parquet store into ClickHouse
  speedycharts-clickhouse list
environment:
  SPEEDYCHARTS_CLICKHOUSE   e.g. http://localhost:8123/speedycharts (the database must exist)
  CLICKHOUSE_USER, CLICKHOUSE_PASSWORD";

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = match args[..] {
        ["copy"] | ["list"] => default_root(),
        ["copy", "--store", dir] => dir.into(),
        _ => return Err(USAGE.into()),
    };
    let url = std::env::var("SPEEDYCHARTS_CLICKHOUSE").map_err(|_| USAGE)?;
    let clickhouse = ClickHouseBarStore::from_env(&url).map_err(|e| e.to_string())?;
    if args[0] == "copy" {
        let from = ParquetBarStore::new(root);
        let (series, bars) = copy_all(&from, &clickhouse, |k, n| {
            println!("{}/{}/{}: {n} bars", k.source, k.instrument, k.timeframe);
        })
        .map_err(|e| e.to_string())?;
        println!("{series} series, {bars} bars copied");
    } else {
        for s in clickhouse.list().map_err(|e| e.to_string())? {
            let k = &s.key;
            println!(
                "{}/{}/{}: {} bars",
                k.source, k.instrument, k.timeframe, s.bars
            );
        }
    }
    Ok(())
}
