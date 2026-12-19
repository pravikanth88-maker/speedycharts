//! Bars in Parquet files: `root/<source>/<instrument>/<timeframe>/<year>.parquet`.
//!
//! Each file holds one calendar year (UTC) of one series, sorted by time, with columns
//! `time` (timestamp, milliseconds, UTC), `open`, `high`, `low`, `close`, `volume` (f64)
//! and the series' metadata (exchange, UTC offset) in the file's key-value metadata.
//! Path parts are percent-encoded where needed, so "NIFTY 50" is `NIFTY%2050`.

use crate::{Result, err};
use arrow_array::{
    Array, ArrayRef, Float64Array, RecordBatch, TimestampMillisecondArray,
    cast::AsArray,
    types::{
        Float32Type, Float64Type, Int32Type, Int64Type, TimestampMicrosecondType,
        TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType, UInt64Type,
    },
};
use arrow_schema::{DataType, Field, Schema, TimeUnit};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;
use speedycharts_model::Bars;
use speedycharts_model::time::civil_from_days;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Which series: where it came from, the instrument, and the bar interval ("1m", "1d").
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeriesKey {
    pub source: String,
    pub instrument: String,
    pub timeframe: String,
}

impl SeriesKey {
    pub fn new(source: &str, instrument: &str, timeframe: &str) -> Self {
        Self {
            source: source.to_string(),
            instrument: instrument.to_string(),
            timeframe: timeframe.to_string(),
        }
    }
}

/// Facts about a series that travel with its files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeriesMeta {
    /// e.g. "NSE"; empty if unknown.
    pub exchange: String,
    /// Seconds added to UTC for exchange-local dates (IST = 19800).
    pub utc_offset_secs: i64,
}

/// One stored series, as listed.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesSummary {
    pub key: SeriesKey,
    pub meta: SeriesMeta,
    pub bars: usize,
    /// First and last bar times (seconds, UTC).
    pub first: i64,
    pub last: i64,
}

/// Bar storage. The default is [`ParquetBarStore`]; others (DuckDB, ClickHouse) can
/// implement the same trait.
pub trait BarStore {
    /// Merge `bars` into the series: bars at times already stored are replaced, others
    /// added. Returns the series' bar count afterwards.
    fn write(&self, key: &SeriesKey, meta: &SeriesMeta, bars: &Bars) -> Result<usize>;
    /// Bars with `from <= time <= to` (seconds, UTC; None = unbounded), in time order.
    fn read(&self, key: &SeriesKey, from: Option<i64>, to: Option<i64>) -> Result<Bars>;
    fn meta(&self, key: &SeriesKey) -> Result<SeriesMeta>;
    /// Every series in the store.
    fn list(&self) -> Result<Vec<SeriesSummary>>;
    /// Remove a series.
    fn delete(&self, key: &SeriesKey) -> Result<()>;
}

/// Parquet files on disk; see the module docs for the layout.
pub struct ParquetBarStore {
    root: PathBuf,
}

const META_EXCHANGE: &str = "speedycharts.exchange";
const META_OFFSET: &str = "speedycharts.utc_offset_secs";
const META_KEY: &str = "speedycharts.key";

impl ParquetBarStore {
    /// A store rooted at `root` (created when first written).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn dir(&self, key: &SeriesKey) -> Result<PathBuf> {
        for part in [&key.source, &key.instrument, &key.timeframe] {
            if part.is_empty() {
                return err("source, instrument and timeframe must not be empty");
            }
        }
        Ok(self
            .root
            .join(encode(&key.source))
            .join(encode(&key.instrument))
            .join(encode(&key.timeframe)))
    }

    /// Year files of a series, oldest first.
    fn years(&self, key: &SeriesKey) -> Result<Vec<(i32, PathBuf)>> {
        let dir = self.dir(key)?;
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(out);
        };
        for e in entries {
            let p = e?.path();
            let year = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".parquet"))
                .and_then(|y| y.parse::<i32>().ok());
            if let Some(y) = year {
                out.push((y, p));
            }
        }
        out.sort();
        Ok(out)
    }

    fn write_year(
        &self,
        path: &Path,
        key: &SeriesKey,
        meta: &SeriesMeta,
        bars: &Bars,
    ) -> Result<()> {
        // Write next to the target, then replace it: readers never see half a file.
        let tmp = path.with_extension("parquet.tmp");
        write_parquet(File::create(&tmp)?, key, meta, bars)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Write bars as one Parquet file (the store's schema and metadata) to `out`.
fn write_parquet<W: std::io::Write + Send>(
    out: W,
    key: &SeriesKey,
    meta: &SeriesMeta,
    bars: &Bars,
) -> Result<()> {
    let schema = Arc::new(schema());
    let columns: Vec<ArrayRef> = vec![
        // Milliseconds: Parquet has no seconds unit, and every tool reads this one.
        Arc::new(
            TimestampMillisecondArray::from(bars.time.iter().map(|t| t * 1000).collect::<Vec<_>>())
                .with_timezone("UTC"),
        ),
        Arc::new(Float64Array::from(bars.open.clone())),
        Arc::new(Float64Array::from(bars.high.clone())),
        Arc::new(Float64Array::from(bars.low.clone())),
        Arc::new(Float64Array::from(bars.close.clone())),
        Arc::new(Float64Array::from(bars.volume.clone())),
    ];
    let batch = RecordBatch::try_new(schema.clone(), columns)?;
    let props = WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
        .set_key_value_metadata(Some(vec![
            KeyValue::new(META_EXCHANGE.into(), meta.exchange.clone()),
            KeyValue::new(META_OFFSET.into(), meta.utc_offset_secs.to_string()),
            KeyValue::new(
                META_KEY.into(),
                format!("{}/{}/{}", key.source, key.instrument, key.timeframe),
            ),
        ]))
        .build();
    let mut w = ArrowWriter::try_new(out, schema, Some(props))?;
    w.write(&batch)?;
    w.close()?;
    Ok(())
}

/// Bars as a Parquet file in memory (for export), readable by DuckDB, pandas and Polars.
pub fn parquet_bytes(key: &SeriesKey, meta: &SeriesMeta, bars: &Bars) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write_parquet(&mut out, key, meta, bars)?;
    Ok(out)
}

fn schema() -> Schema {
    Schema::new(vec![
        Field::new(
            "time",
            DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into())),
            false,
        ),
        Field::new("open", DataType::Float64, false),
        Field::new("high", DataType::Float64, false),
        Field::new("low", DataType::Float64, false),
        Field::new("close", DataType::Float64, false),
        Field::new("volume", DataType::Float64, false),
    ])
}

/// UTC calendar year of a time in seconds.
fn year_of(t: i64) -> i32 {
    civil_from_days(t.div_euclid(86_400)).year
}

/// Merge two time-sorted series; on equal times `new` wins.
fn merge(old: &Bars, new: &Bars) -> Bars {
    let mut out = Bars::default();
    let (mut i, mut j) = (0, 0);
    let push = |out: &mut Bars, b: &Bars, k: usize| {
        out.push(
            b.time[k],
            b.open[k],
            b.high[k],
            b.low[k],
            b.close[k],
            b.volume[k],
        );
    };
    while i < old.len() || j < new.len() {
        if j >= new.len() || (i < old.len() && old.time[i] < new.time[j]) {
            push(&mut out, old, i);
            i += 1;
        } else {
            if i < old.len() && old.time[i] == new.time[j] {
                i += 1;
            }
            push(&mut out, new, j);
            j += 1;
        }
    }
    out
}

impl BarStore for ParquetBarStore {
    fn write(&self, key: &SeriesKey, meta: &SeriesMeta, bars: &Bars) -> Result<usize> {
        let dir = self.dir(key)?;
        fs::create_dir_all(&dir)?;
        let bars = sorted_unique(bars);
        let mut start = 0;
        while start < bars.len() {
            let year = year_of(bars.time[start]);
            let mut end = start;
            while end < bars.len() && year_of(bars.time[end]) == year {
                end += 1;
            }
            let slice = slice(&bars, start, end);
            let path = dir.join(format!("{year}.parquet"));
            let merged = if path.exists() {
                merge(&read_file(&path)?.0, &slice)
            } else {
                slice
            };
            self.write_year(&path, key, meta, &merged)?;
            start = end;
        }
        // Keep the metadata of older years in step with the newest write.
        let mut total = 0;
        for (_, path) in self.years(key)? {
            let (b, m) = read_file(&path)?;
            total += b.len();
            if m != *meta {
                self.write_year(&path, key, meta, &b)?;
            }
        }
        Ok(total)
    }

    fn read(&self, key: &SeriesKey, from: Option<i64>, to: Option<i64>) -> Result<Bars> {
        let (lo, hi) = (from.unwrap_or(i64::MIN), to.unwrap_or(i64::MAX));
        let mut out = Bars::default();
        for (year, path) in self.years(key)? {
            if from.is_some_and(|f| year < year_of(f)) || to.is_some_and(|t| year > year_of(t)) {
                continue;
            }
            let (b, _) = read_file(&path)?;
            for i in 0..b.len() {
                if (lo..=hi).contains(&b.time[i]) {
                    out.push(
                        b.time[i],
                        b.open[i],
                        b.high[i],
                        b.low[i],
                        b.close[i],
                        b.volume[i],
                    );
                }
            }
        }
        Ok(out)
    }

    fn meta(&self, key: &SeriesKey) -> Result<SeriesMeta> {
        match self.years(key)?.last() {
            Some((_, p)) => file_meta(p),
            None => err(format!(
                "no series {}/{}/{}",
                key.source, key.instrument, key.timeframe
            )),
        }
    }

    fn list(&self) -> Result<Vec<SeriesSummary>> {
        let mut out = Vec::new();
        for s in subdirs(&self.root)? {
            for i in subdirs(&s)? {
                for t in subdirs(&i)? {
                    let name =
                        |p: &Path| decode(&p.file_name().unwrap_or_default().to_string_lossy());
                    let key = SeriesKey {
                        source: name(&s),
                        instrument: name(&i),
                        timeframe: name(&t),
                    };
                    let years = self.years(&key)?;
                    let (Some((_, first)), Some((_, last))) = (years.first(), years.last()) else {
                        continue;
                    };
                    let mut bars = 0;
                    for (_, p) in &years {
                        bars += row_count(p)?;
                    }
                    let (fb, _) = read_file(first)?;
                    let (lb, meta) = read_file(last)?;
                    let (Some(&f), Some(&l)) = (fb.time.first(), lb.time.last()) else {
                        continue;
                    };
                    out.push(SeriesSummary {
                        key,
                        meta,
                        bars,
                        first: f,
                        last: l,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    fn delete(&self, key: &SeriesKey) -> Result<()> {
        let dir = self.dir(key)?;
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }
}

fn subdirs(p: &Path) -> Result<Vec<PathBuf>> {
    let Ok(entries) = fs::read_dir(p) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for e in entries {
        let e = e?;
        if e.file_type()?.is_dir() {
            out.push(e.path());
        }
    }
    out.sort();
    Ok(out)
}

fn slice(b: &Bars, from: usize, to: usize) -> Bars {
    Bars {
        time: b.time[from..to].to_vec(),
        open: b.open[from..to].to_vec(),
        high: b.high[from..to].to_vec(),
        low: b.low[from..to].to_vec(),
        close: b.close[from..to].to_vec(),
        volume: b.volume[from..to].to_vec(),
    }
}

/// Sorted by time; on duplicate times the later row wins.
pub(crate) fn sorted_unique(b: &Bars) -> Bars {
    let mut idx: Vec<usize> = (0..b.len()).collect();
    idx.sort_by_key(|&i| (b.time[i], i));
    let mut out = Bars::default();
    for (n, &i) in idx.iter().enumerate() {
        if idx.get(n + 1).is_some_and(|&j| b.time[j] == b.time[i]) {
            continue;
        }
        out.push(
            b.time[i],
            b.open[i],
            b.high[i],
            b.low[i],
            b.close[i],
            b.volume[i],
        );
    }
    out
}

fn row_count(path: &Path) -> Result<usize> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    Ok(builder.metadata().file_metadata().num_rows() as usize)
}

fn file_meta(path: &Path) -> Result<SeriesMeta> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    Ok(meta_of(
        builder.metadata().file_metadata().key_value_metadata(),
    ))
}

fn meta_of(kv: Option<&Vec<KeyValue>>) -> SeriesMeta {
    let get = |k: &str| {
        kv.and_then(|v| v.iter().find(|e| e.key == k))
            .and_then(|e| e.value.clone())
            .unwrap_or_default()
    };
    SeriesMeta {
        exchange: get(META_EXCHANGE),
        utc_offset_secs: get(META_OFFSET).parse().unwrap_or(0),
    }
}

/// Read a bar file: ours, or any Parquet file with a time column and OHLC(V) columns
/// (names matched case-insensitively; see [`crate::import`]).
pub(crate) fn read_file(path: &Path) -> Result<(Bars, SeriesMeta)> {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    let meta = meta_of(builder.metadata().file_metadata().key_value_metadata());
    let schema = builder.schema().clone();
    let find = |names: &[&str]| -> Option<usize> {
        schema
            .fields()
            .iter()
            .position(|f| names.iter().any(|n| f.name().eq_ignore_ascii_case(n)))
    };
    let Some(tc) = find(&["time", "timestamp", "datetime", "date", "ts"]) else {
        return err(format!("{}: no time column", path.display()));
    };
    let cols = ["open", "high", "low", "close"].map(|n| find(&[n]));
    if cols.iter().any(Option::is_none) {
        return err(format!(
            "{}: needs open, high, low and close columns",
            path.display()
        ));
    }
    let vc = find(&["volume", "vol"]);
    let mut out = Bars::default();
    for batch in builder.build()? {
        let batch = batch?;
        let time = time_column(batch.column(tc).as_ref(), path)?;
        let num = |c: usize| float_column(batch.column(c).as_ref(), path);
        let [o, h, l, c] = cols.map(|c| c.expect("checked"));
        let (o, h, l, c) = (num(o)?, num(h)?, num(l)?, num(c)?);
        let v = match vc {
            Some(v) => num(v)?,
            None => vec![0.0; time.len()],
        };
        for i in 0..time.len() {
            out.push(time[i], o[i], h[i], l[i], c[i], v[i]);
        }
    }
    Ok((out, meta))
}

/// Seconds since the epoch from a timestamp or integer column. Integers are read as
/// seconds, or milliseconds/microseconds/nanoseconds by magnitude.
fn time_column(a: &dyn Array, path: &Path) -> Result<Vec<i64>> {
    let secs: Vec<i64> = match a.data_type() {
        DataType::Timestamp(TimeUnit::Second, _) => {
            a.as_primitive::<TimestampSecondType>().values().to_vec()
        }
        DataType::Timestamp(TimeUnit::Millisecond, _) => a
            .as_primitive::<TimestampMillisecondType>()
            .values()
            .iter()
            .map(|v| v.div_euclid(1_000))
            .collect(),
        DataType::Timestamp(TimeUnit::Microsecond, _) => a
            .as_primitive::<TimestampMicrosecondType>()
            .values()
            .iter()
            .map(|v| v.div_euclid(1_000_000))
            .collect(),
        DataType::Timestamp(TimeUnit::Nanosecond, _) => a
            .as_primitive::<TimestampNanosecondType>()
            .values()
            .iter()
            .map(|v| v.div_euclid(1_000_000_000))
            .collect(),
        DataType::Int64 => a
            .as_primitive::<Int64Type>()
            .values()
            .iter()
            .map(|&v| crate::import::epoch_to_secs(v))
            .collect(),
        DataType::Date32 => a
            .as_primitive::<arrow_array::types::Date32Type>()
            .values()
            .iter()
            .map(|&d| d as i64 * 86_400)
            .collect(),
        t => {
            return err(format!(
                "{}: time column has unsupported type {t}",
                path.display()
            ));
        }
    };
    Ok(secs)
}

fn float_column(a: &dyn Array, path: &Path) -> Result<Vec<f64>> {
    let null = |i: usize| a.is_null(i);
    let v: Vec<f64> = match a.data_type() {
        DataType::Float64 => a.as_primitive::<Float64Type>().values().to_vec(),
        DataType::Float32 => a
            .as_primitive::<Float32Type>()
            .values()
            .iter()
            .map(|&v| v as f64)
            .collect(),
        DataType::Int64 => a
            .as_primitive::<Int64Type>()
            .values()
            .iter()
            .map(|&v| v as f64)
            .collect(),
        DataType::Int32 => a
            .as_primitive::<Int32Type>()
            .values()
            .iter()
            .map(|&v| v as f64)
            .collect(),
        DataType::UInt64 => a
            .as_primitive::<UInt64Type>()
            .values()
            .iter()
            .map(|&v| v as f64)
            .collect(),
        t => {
            return err(format!(
                "{}: price/volume column has unsupported type {t}",
                path.display()
            ));
        }
    };
    Ok(v.into_iter()
        .enumerate()
        .map(|(i, x)| if null(i) { f64::NAN } else { x })
        .collect())
}

/// Path-safe name: keeps letters, digits, '.', '_' and '-' (not a leading '.'),
/// percent-encodes the rest.
pub(crate) fn encode(s: &str) -> String {
    let mut out = String::new();
    for (i, b) in s.bytes().enumerate() {
        let keep = b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || (b == b'.' && i > 0);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// For tests: a plain i64 column.
#[cfg(test)]
pub(crate) fn int64(v: Vec<i64>) -> ArrayRef {
    Arc::new(arrow_array::Int64Array::from(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::synthetic;

    #[test]
    fn names_round_trip() {
        for s in [
            "NIFTY 50",
            "M&M",
            "BAJAJ-AUTO",
            "a/b\\c",
            ".hidden",
            "1d",
            "ÄÖ",
        ] {
            let e = encode(s);
            assert!(
                e.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"%._-".contains(&b)),
                "{e}"
            );
            assert_eq!(decode(&e), s);
        }
        assert_eq!(encode("NIFTY 50"), "NIFTY%2050");
    }

    #[test]
    fn write_read_merge_list_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = ParquetBarStore::new(dir.path());
        let key = SeriesKey::new("kite", "NIFTY 50", "1d");
        let meta = SeriesMeta {
            exchange: "NSE".into(),
            utc_offset_secs: 19_800,
        };
        let all = synthetic::daily(1200, 100.0, 3); // several calendar years
        let mut first = all.clone();
        first.truncate(800);
        assert_eq!(store.write(&key, &meta, &first).unwrap(), 800);
        // Overlapping write: bars 700.. replace and extend.
        let mut tail = slice(&all, 700, 1200);
        tail.close[0] = 1.0;
        assert_eq!(store.write(&key, &meta, &tail).unwrap(), 1200);
        let back = store.read(&key, None, None).unwrap();
        assert_eq!(back.time, all.time);
        assert_eq!(back.close[700], 1.0);
        assert_eq!(back.close[699], all.close[699]);
        assert_eq!(back.volume, all.volume);
        // Range read.
        let r = store
            .read(&key, Some(all.time[100]), Some(all.time[199]))
            .unwrap();
        assert_eq!(r.len(), 100);
        assert_eq!(r.time[0], all.time[100]);
        // Listing.
        let list = store.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].key, key);
        assert_eq!(list[0].bars, 1200);
        assert_eq!(list[0].meta, meta);
        assert_eq!((list[0].first, list[0].last), (all.time[0], all.time[1199]));
        assert!(dir.path().join("kite/NIFTY%2050/1d").is_dir());
        store.delete(&key).unwrap();
        assert!(store.list().unwrap().is_empty());
        assert!(store.read(&key, None, None).unwrap().is_empty());
    }

    #[test]
    fn duplicates_keep_the_last_row() {
        let mut b = Bars::default();
        for (t, c) in [(3, 1.0), (1, 2.0), (3, 3.0), (2, 4.0)] {
            b.push(t, c, 9.0, 0.0, c, 0.0);
        }
        let s = sorted_unique(&b);
        assert_eq!(s.time, vec![1, 2, 3]);
        assert_eq!(s.close, vec![2.0, 4.0, 3.0]);
    }

    #[test]
    fn reads_foreign_parquet_with_other_types() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.parquet");
        let schema = Arc::new(Schema::new(vec![
            Field::new("Timestamp", DataType::Int64, false),
            Field::new("Open", DataType::Float32, false),
            Field::new("High", DataType::Float64, false),
            Field::new("Low", DataType::Float64, false),
            Field::new("Close", DataType::Int64, false),
        ]));
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                int64(vec![1_700_000_000_000, 1_700_000_060_000]), // milliseconds
                Arc::new(arrow_array::Float32Array::from(vec![1.5f32, 2.5])),
                Arc::new(Float64Array::from(vec![2.0, 3.0])),
                Arc::new(Float64Array::from(vec![1.0, 2.0])),
                int64(vec![2, 3]),
            ],
        )
        .unwrap();
        let mut w = ArrowWriter::try_new(File::create(&path).unwrap(), schema, None).unwrap();
        w.write(&batch).unwrap();
        w.close().unwrap();
        let (b, _) = read_file(&path).unwrap();
        assert_eq!(b.time, vec![1_700_000_000, 1_700_000_060]);
        assert_eq!(b.open, vec![1.5, 2.5]);
        assert_eq!(b.close, vec![2.0, 3.0]);
        assert_eq!(b.volume, vec![0.0, 0.0]);
    }
}
