//! Bars in a ClickHouse server, for people who already run one: the same [`BarStore`] as
//! the Parquet files, over ClickHouse's HTTP interface.
//!
//! Nothing needs it. It is used when `SPEEDYCHARTS_CLICKHOUSE` holds an address such as
//! `http://localhost:8123/speedycharts` (the path is the database, which must exist). User
//! and password come from `CLICKHOUSE_USER` and `CLICKHOUSE_PASSWORD`; they are not kept
//! anywhere. Drawings, layouts and settings stay in SQLite.
//!
//! Two tables are made when bars are first written: `bars`, one row per bar, and `series`,
//! one row per series. Both are `ReplacingMergeTree`s: writing a bar again adds a newer row,
//! which hides the older one.

use reqwest::blocking::{Client, RequestBuilder};
use speedycharts_model::Bars;
use speedycharts_store::{
    BarStore, ParquetBarStore, Result, SeriesKey, SeriesMeta, SeriesSummary, StoreError,
    default_root,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ADDRESS: &str = "SPEEDYCHARTS_CLICKHOUSE";

const TABLES: [&str; 2] = [
    "CREATE TABLE IF NOT EXISTS bars (
        source LowCardinality(String), instrument LowCardinality(String), timeframe LowCardinality(String),
        time DateTime64(3, 'UTC') CODEC(DoubleDelta, ZSTD),
        open Float64 CODEC(ZSTD), high Float64 CODEC(ZSTD), low Float64 CODEC(ZSTD), close Float64 CODEC(ZSTD),
        volume Float64 CODEC(ZSTD), version UInt64 CODEC(ZSTD)
    ) ENGINE = ReplacingMergeTree(version) ORDER BY (source, instrument, timeframe, time)",
    "CREATE TABLE IF NOT EXISTS series (
        source String, instrument String, timeframe String,
        exchange String, utc_offset_secs Int64, version UInt64
    ) ENGINE = ReplacingMergeTree(version) ORDER BY (source, instrument, timeframe)",
];

/// Rows sent in one request.
const BATCH: usize = 500_000;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(StoreError(msg.into()))
}

/// Whether this computer is set up to keep its bars in ClickHouse.
pub fn configured() -> bool {
    std::env::var(ADDRESS).is_ok_and(|url| !url.trim().is_empty())
}

/// The bar store this computer is set up for: ClickHouse if `SPEEDYCHARTS_CLICKHOUSE` is
/// set, else the Parquet files.
pub fn open() -> Result<Box<dyn BarStore + Send + Sync>> {
    match std::env::var(ADDRESS) {
        Ok(url) if !url.trim().is_empty() => Ok(Box::new(ClickHouseBarStore::from_env(&url)?)),
        _ => Ok(Box::new(ParquetBarStore::new(default_root()))),
    }
}

pub struct ClickHouseBarStore {
    http: Client,
    url: reqwest::Url,
    database: String,
    user: String,
    password: String,
    /// Whether the tables are known to exist.
    ready: AtomicBool,
}

impl ClickHouseBarStore {
    /// `url` as in the module's description.
    pub fn new(url: &str, user: &str, password: &str) -> Result<Self> {
        let mut url = reqwest::Url::parse(url.trim())
            .map_err(|e| StoreError(format!("{ADDRESS} is not an address: {e}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return err(format!("{ADDRESS} must start with http:// or https://"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return err(format!(
                "leave the user and password out of {ADDRESS}: use CLICKHOUSE_USER and CLICKHOUSE_PASSWORD"
            ));
        }
        let database = match url.path().trim_matches('/') {
            "" => "default".to_string(),
            d => d.to_string(),
        };
        url.set_path("/");
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| StoreError(e.to_string()))?;
        Ok(Self {
            http,
            url,
            database,
            user: user.to_string(),
            password: password.to_string(),
            ready: AtomicBool::new(false),
        })
    }

    pub fn from_env(url: &str) -> Result<Self> {
        let var = |name: &str| std::env::var(name).ok();
        Self::new(
            url,
            &var("CLICKHOUSE_USER").unwrap_or_else(|| "default".into()),
            &var("CLICKHOUSE_PASSWORD").unwrap_or_default(),
        )
    }

    fn request(&self, query: &str, params: &[(&str, &str)]) -> RequestBuilder {
        let params: Vec<(String, &str)> = params
            .iter()
            .map(|(k, v)| (format!("param_{k}"), *v))
            .collect();
        self.http
            .post(self.url.clone())
            .header("X-ClickHouse-User", &self.user)
            .header("X-ClickHouse-Key", &self.password)
            .query(&[
                ("database", self.database.as_str()),
                ("query", query),
                // An error in the middle of an answer still arrives as an error.
                ("wait_end_of_query", "1"),
            ])
            .query(&params)
    }

    fn send(&self, r: RequestBuilder) -> Result<Vec<u8>> {
        // Without the address: it may name a private server.
        let fail = |e: reqwest::Error| StoreError(format!("ClickHouse: {}", e.without_url()));
        let r = r.send().map_err(fail)?;
        let status = r.status();
        let body = r.bytes().map_err(fail)?;
        if !status.is_success() {
            let text = String::from_utf8_lossy(&body);
            let first = text.lines().next().unwrap_or_default();
            return err(format!("ClickHouse ({status}): {first}"));
        }
        Ok(body.to_vec())
    }

    fn run(&self, query: &str, params: &[(&str, &str)]) -> Result<Vec<u8>> {
        self.send(self.request(query, params).body(Vec::new()))
    }

    fn make_tables(&self) -> Result<()> {
        if !self.ready.load(Ordering::Relaxed) {
            for t in TABLES {
                self.run(t, &[])?;
            }
            self.ready.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Whether bars were ever written: reading an empty database is not an error.
    fn has_tables(&self) -> Result<bool> {
        if self.ready.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let n = self.run(
            "SELECT count() FROM system.tables WHERE database = currentDatabase() AND name IN ('bars', 'series') FORMAT RowBinary",
            &[],
        )?;
        let has = Row(&n).i64()? == TABLES.len() as i64;
        self.ready.store(has, Ordering::Relaxed);
        Ok(has)
    }

    fn count(&self, key: &SeriesKey) -> Result<usize> {
        let q = format!("SELECT count() FROM bars FINAL WHERE {THIS} FORMAT RowBinary");
        Ok(Row(&self.run(&q, &of(key))?).i64()? as usize)
    }
}

const THIS: &str = "source = {source:String} AND instrument = {instrument:String} AND timeframe = {timeframe:String}";

fn of(key: &SeriesKey) -> [(&'static str, &str); 3] {
    [
        ("source", &key.source),
        ("instrument", &key.instrument),
        ("timeframe", &key.timeframe),
    ]
}

/// Reads ClickHouse's RowBinary: numbers little-endian, strings after their length.
struct Row<'a>(&'a [u8]);

impl Row<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let Some((head, rest)) = self.0.split_first_chunk::<N>() else {
            return err("ClickHouse: the answer ended early");
        };
        self.0 = rest;
        Ok(*head)
    }

    fn i64(&mut self) -> Result<i64> {
        self.take().map(i64::from_le_bytes)
    }

    fn f64(&mut self) -> Result<f64> {
        self.take().map(f64::from_le_bytes)
    }

    fn string(&mut self) -> Result<String> {
        let (mut len, mut shift) = (0usize, 0);
        loop {
            let [b] = self.take()?;
            len |= ((b & 127) as usize) << shift;
            shift += 7;
            if b < 128 {
                break;
            }
            if shift > 28 {
                return err("ClickHouse: the answer is not in the expected form");
            }
        }
        if self.0.len() < len {
            return err("ClickHouse: the answer ended early");
        }
        let (s, rest) = self.0.split_at(len);
        self.0 = rest;
        Ok(String::from_utf8_lossy(s).into_owned())
    }
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len();
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(s.as_bytes());
}

impl BarStore for ClickHouseBarStore {
    fn write(&self, key: &SeriesKey, meta: &SeriesMeta, bars: &Bars) -> Result<usize> {
        if key.source.is_empty() || key.instrument.is_empty() || key.timeframe.is_empty() {
            return err("source, instrument and timeframe must not be empty");
        }
        self.make_tables()?;
        let version = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as u64);
        let mut names = Vec::new();
        for s in [&key.source, &key.instrument, &key.timeframe] {
            put_string(&mut names, s);
        }
        let mut start = 0;
        while start < bars.len() {
            let end = bars.len().min(start + BATCH);
            let mut rows = Vec::with_capacity((end - start) * (names.len() + 56));
            for i in start..end {
                rows.extend_from_slice(&names);
                rows.extend_from_slice(&(bars.time[i] * 1000).to_le_bytes());
                for col in [&bars.open, &bars.high, &bars.low, &bars.close, &bars.volume] {
                    rows.extend_from_slice(&col[i].to_le_bytes());
                }
                // Of two bars at one time the later row wins, as in the Parquet store.
                rows.extend_from_slice(&(version + i as u64).to_le_bytes());
            }
            let q = "INSERT INTO bars (source, instrument, timeframe, time, open, high, low, close, volume, version) FORMAT RowBinary";
            self.send(self.request(q, &[]).body(rows))?;
            start = end;
        }
        let mut row = names;
        put_string(&mut row, &meta.exchange);
        row.extend_from_slice(&meta.utc_offset_secs.to_le_bytes());
        row.extend_from_slice(&version.to_le_bytes());
        let q = "INSERT INTO series (source, instrument, timeframe, exchange, utc_offset_secs, version) FORMAT RowBinary";
        self.send(self.request(q, &[]).body(row))?;
        self.count(key)
    }

    fn read(&self, key: &SeriesKey, from: Option<i64>, to: Option<i64>) -> Result<Bars> {
        let mut out = Bars::default();
        if !self.has_tables()? {
            return Ok(out);
        }
        let mut q = format!(
            "SELECT toUnixTimestamp64Milli(time), open, high, low, close, volume FROM bars FINAL WHERE {THIS}"
        );
        for (op, t) in [(">=", from), ("<=", to)] {
            if let Some(t) = t {
                let ms = t.saturating_mul(1000);
                q.push_str(&format!(
                    " AND time {op} fromUnixTimestamp64Milli(toInt64({ms}), 'UTC')"
                ));
            }
        }
        q.push_str(" ORDER BY time FORMAT RowBinary");
        let body = self.run(&q, &of(key))?;
        let mut r = Row(&body);
        while !r.0.is_empty() {
            let t = r.i64()?.div_euclid(1000);
            let [o, h, l, c, v] = [r.f64()?, r.f64()?, r.f64()?, r.f64()?, r.f64()?];
            out.push(t, o, h, l, c, v);
        }
        Ok(out)
    }

    fn meta(&self, key: &SeriesKey) -> Result<SeriesMeta> {
        let body = if self.has_tables()? {
            let q = format!(
                "SELECT exchange, utc_offset_secs FROM series FINAL WHERE {THIS} FORMAT RowBinary"
            );
            self.run(&q, &of(key))?
        } else {
            Vec::new()
        };
        if body.is_empty() {
            return err(format!(
                "no such series: {}/{}/{}",
                key.source, key.instrument, key.timeframe
            ));
        }
        let mut r = Row(&body);
        Ok(SeriesMeta {
            exchange: r.string()?,
            utc_offset_secs: r.i64()?,
        })
    }

    fn list(&self) -> Result<Vec<SeriesSummary>> {
        if !self.has_tables()? {
            return Ok(Vec::new());
        }
        let body = self.run(
            "SELECT toString(b.source), toString(b.instrument), toString(b.timeframe), s.exchange, s.utc_offset_secs, b.n, b.first, b.last
             FROM (
                SELECT source, instrument, timeframe, toInt64(count()) AS n,
                    toUnixTimestamp64Milli(min(time)) AS first, toUnixTimestamp64Milli(max(time)) AS last
                FROM bars FINAL GROUP BY source, instrument, timeframe
             ) AS b
             LEFT JOIN (SELECT * FROM series FINAL) AS s
             ON b.source = s.source AND b.instrument = s.instrument AND b.timeframe = s.timeframe
             ORDER BY 1, 2, 3 FORMAT RowBinary",
            &[],
        )?;
        let mut r = Row(&body);
        let mut out = Vec::new();
        while !r.0.is_empty() {
            out.push(SeriesSummary {
                key: SeriesKey {
                    source: r.string()?,
                    instrument: r.string()?,
                    timeframe: r.string()?,
                },
                meta: SeriesMeta {
                    exchange: r.string()?,
                    utc_offset_secs: r.i64()?,
                },
                bars: r.i64()? as usize,
                first: r.i64()?.div_euclid(1000),
                last: r.i64()?.div_euclid(1000),
            });
        }
        Ok(out)
    }

    fn delete(&self, key: &SeriesKey) -> Result<()> {
        if self.has_tables()? {
            for table in ["bars", "series"] {
                self.run(&format!("DELETE FROM {table} WHERE {THIS}"), &of(key))?;
            }
        }
        Ok(())
    }
}

/// Copy every series of `from` into `to`. Returns series and bars copied.
pub fn copy_all(
    from: &dyn BarStore,
    to: &dyn BarStore,
    mut on_series: impl FnMut(&SeriesKey, usize),
) -> Result<(usize, usize)> {
    let (mut series, mut bars) = (0, 0);
    for s in from.list()? {
        let b = from.read(&s.key, None, None)?;
        to.write(&s.key, &s.meta, &b)?;
        on_series(&s.key, b.len());
        series += 1;
        bars += b.len();
    }
    Ok((series, bars))
}
