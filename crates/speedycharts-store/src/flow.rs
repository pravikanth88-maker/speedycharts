//! Recorded trades and order-book snapshots, in Parquet files:
//! `root/<source>/<instrument>/<from>-<to>.trades.parquet` and `….book.parquet`.
//!
//! A file's name says which span (UTC ms) it covers, whether or not anything traded in
//! it. Files of one recording follow on each other without a hole, so a hole between
//! two files is a time nobody was recording ([`Recorded::gaps`]).

use crate::bars::{decode, encode};
use crate::{Result, err};
use arrow_array::{
    ArrayRef, BooleanArray, Float64Array, RecordBatch, TimestampMillisecondArray,
    cast::AsArray,
    types::{Float64Type, TimestampMillisecondType},
};
use arrow_schema::{DataType, Field, Schema, TimeUnit};
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::basic::{Compression, ZstdLevel};
use parquet::file::metadata::KeyValue;
use parquet::file::properties::WriterProperties;
use speedycharts_model::flow::{Depth, Trade};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const META_ESTIMATED: &str = "speedycharts.estimated";
/// Rows held before a part is written.
const PART_ROWS: usize = 200_000;
/// The longest a part covers, so a crash loses at most this much.
const PART_MS: i64 = 60_000;
/// Trades may arrive this much later than others with a newer time.
const LATE_MS: i64 = 2_000;

/// Next to a bar store: `…/store` keeps its recordings in `…/store-flow`.
pub fn flow_root(bars: &Path) -> PathBuf {
    let mut name = bars.file_name().unwrap_or_default().to_os_string();
    name.push("-flow");
    bars.with_file_name(name)
}

pub struct FlowStore {
    root: PathBuf,
}

/// What was recorded of one instrument in a span.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorded {
    pub trades: Vec<Trade>,
    pub books: Vec<Depth>,
    /// The sides of the trades were estimated from snapshots.
    pub estimated: bool,
    /// Holes between recordings, UTC ms.
    pub gaps: Vec<(i64, i64)>,
}

/// One recorded instrument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowSummary {
    pub source: String,
    pub instrument: String,
    pub from_ms: i64,
    pub to_ms: i64,
}

struct Part {
    from: i64,
    to: i64,
    /// Without the ending.
    stem: PathBuf,
}

impl Part {
    fn trades(&self) -> PathBuf {
        with_ending(&self.stem, ".trades.parquet")
    }

    fn book(&self) -> PathBuf {
        with_ending(&self.stem, ".book.parquet")
    }
}

fn with_ending(stem: &Path, ending: &str) -> PathBuf {
    let mut s = stem.as_os_str().to_os_string();
    s.push(ending);
    s.into()
}

impl FlowStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn dir(&self, source: &str, instrument: &str) -> Result<PathBuf> {
        if source.is_empty() || instrument.is_empty() {
            return err("source and instrument must not be empty");
        }
        Ok(self.root.join(encode(source)).join(encode(instrument)))
    }

    /// Parts of one instrument by time.
    fn parts(dir: &Path) -> Result<Vec<Part>> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(dir) else {
            return Ok(out);
        };
        for e in entries {
            let p = e?.path();
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let Some(stem) = name.strip_suffix(".trades.parquet") else {
                continue;
            };
            if let Some((a, b)) = stem.split_once('-')
                && let (Ok(from), Ok(to)) = (a.parse(), b.parse())
            {
                out.push(Part {
                    from,
                    to,
                    stem: dir.join(stem),
                });
            }
        }
        // Longest first: a joined part comes before leftovers of the ones it was made from.
        out.sort_by_key(|p| (p.from, std::cmp::Reverse(p.to)));
        Ok(out)
    }

    pub fn list(&self) -> Result<Vec<FlowSummary>> {
        let mut out = Vec::new();
        let dirs = |p: &Path| -> Vec<PathBuf> {
            fs::read_dir(p)
                .map(|d| {
                    d.filter_map(|e| Some(e.ok()?.path()))
                        .filter(|p| p.is_dir())
                        .collect()
                })
                .unwrap_or_default()
        };
        let name = |p: &Path| decode(&p.file_name().unwrap_or_default().to_string_lossy());
        for s in dirs(&self.root) {
            for i in dirs(&s) {
                let parts = Self::parts(&i)?;
                if let (Some(a), Some(b)) = (parts.first(), parts.iter().map(|p| p.to).max()) {
                    out.push(FlowSummary {
                        source: name(&s),
                        instrument: name(&i),
                        from_ms: a.from,
                        to_ms: b,
                    });
                }
            }
        }
        out.sort_by(|a, b| (&a.source, &a.instrument).cmp(&(&b.source, &b.instrument)));
        Ok(out)
    }

    /// Everything recorded from `from` to `to` (UTC ms, inclusive).
    pub fn read(&self, source: &str, instrument: &str, from: i64, to: i64) -> Result<Recorded> {
        let mut out = Recorded::default();
        let mut covered = i64::MIN;
        for p in Self::parts(&self.dir(source, instrument)?)? {
            if covered != i64::MIN && p.from > covered && p.from >= from && covered <= to {
                out.gaps.push((covered, p.from));
            }
            // A part left behind by an interrupted join repeats what came before.
            let start = covered;
            covered = covered.max(p.to);
            if p.to < from || p.from > to || p.to <= start {
                continue;
            }
            let (trades, estimated) = read_trades(&p.trades())?;
            let inside = |t: i64| t >= from.max(start) && t <= to;
            out.trades
                .extend(trades.into_iter().filter(|t| inside(t.time_ms)));
            out.estimated |= estimated;
            if p.book().exists() {
                out.books.extend(
                    read_books(&p.book())?
                        .into_iter()
                        .filter(|b| inside(b.time_ms)),
                );
            }
        }
        Ok(out)
    }

    /// Start recording an instrument at `now_ms`.
    pub fn record(
        &self,
        source: &str,
        instrument: &str,
        estimated: bool,
        now_ms: i64,
    ) -> Result<FlowWriter> {
        let dir = self.dir(source, instrument)?;
        fs::create_dir_all(&dir)?;
        Ok(FlowWriter {
            dir,
            estimated,
            from: now_ms,
            last: now_ms,
            trades: Vec::new(),
            books: Vec::new(),
            parts: Vec::new(),
        })
    }
}

/// One recording under way. Call [`FlowWriter::finish`] when the stream ends; until
/// then parts are on disk up to a minute ago.
pub struct FlowWriter {
    dir: PathBuf,
    estimated: bool,
    /// Start of the part being collected, and the newest time heard of.
    from: i64,
    last: i64,
    trades: Vec<Trade>,
    books: Vec<Depth>,
    /// Parts this recording has written.
    parts: Vec<(i64, i64)>,
}

impl FlowWriter {
    pub fn trade(&mut self, mut t: Trade) -> Result<()> {
        let at = t.time_ms;
        // Later than allowed for: its part is written, so it goes to the start of this one.
        if !self.parts.is_empty() {
            t.time_ms = at.max(self.from);
        }
        // A trade from before the recording began is not part of it.
        if t.valid() && t.time_ms >= self.from {
            self.trades.push(t);
        }
        self.alive(at)
    }

    pub fn book(&mut self, d: Depth) -> Result<()> {
        let at = d.time_ms;
        if at >= self.from {
            self.books.push(d);
        }
        self.alive(at)
    }

    /// The stream was up at `now_ms`, whether or not anything traded.
    pub fn alive(&mut self, now_ms: i64) -> Result<()> {
        self.last = self.last.max(now_ms);
        let rows = self.trades.len() + self.books.len() * 20;
        if self.last - self.from >= PART_MS || rows >= PART_ROWS {
            self.write_part(self.last - LATE_MS, false)?;
        }
        Ok(())
    }

    /// Put everything heard so far on disk, so it can be read.
    pub fn flush(&mut self) -> Result<()> {
        self.write_part(self.last, false)
    }

    /// Write what came before `to`, and at `to` itself for the `end` of the recording.
    fn write_part(&mut self, to: i64, end: bool) -> Result<()> {
        if to <= self.from {
            return Ok(());
        }
        let goes = |t: i64| t < to || (end && t == to);
        self.trades.sort_by_key(|t| t.time_ms);
        let trades = self.trades.partition_point(|t| goes(t.time_ms));
        let books = self.books.partition_point(|b| goes(b.time_ms));
        let stem = self.dir.join(format!("{}-{to}", self.from));
        write_files(
            &stem,
            &self.trades[..trades],
            &self.books[..books],
            self.estimated,
        )?;
        self.parts.push((self.from, to));
        self.from = to;
        self.trades.drain(..trades);
        self.books.drain(..books);
        Ok(())
    }

    /// Write what is left and join this recording's parts into one.
    pub fn finish(mut self) -> Result<()> {
        self.write_part(self.last, true)?;
        let (Some(&(from, _)), Some(&(_, to))) = (self.parts.first(), self.parts.last()) else {
            return Ok(());
        };
        if self.parts.len() < 2 {
            return Ok(());
        }
        let (mut trades, mut books) = (Vec::new(), Vec::new());
        let parts: Vec<Part> = self
            .parts
            .iter()
            .map(|&(from, to)| Part {
                from,
                to,
                stem: self.dir.join(format!("{from}-{to}")),
            })
            .collect();
        for p in &parts {
            trades.extend(read_trades(&p.trades())?.0);
            if p.book().exists() {
                books.extend(read_books(&p.book())?);
            }
        }
        trades.sort_by_key(|t| t.time_ms);
        write_files(
            &self.dir.join(format!("{from}-{to}")),
            &trades,
            &books,
            self.estimated,
        )?;
        for p in parts {
            fs::remove_file(p.trades())?;
            if p.book().exists() {
                fs::remove_file(p.book())?;
            }
        }
        Ok(())
    }
}

fn time_field() -> Field {
    let t = DataType::Timestamp(TimeUnit::Millisecond, Some("UTC".into()));
    Field::new("time", t, false)
}

fn times(v: Vec<i64>) -> ArrayRef {
    Arc::new(TimestampMillisecondArray::from(v).with_timezone("UTC"))
}

/// The book first: a part counts once its trades file is there.
fn write_files(stem: &Path, trades: &[Trade], books: &[Depth], estimated: bool) -> Result<()> {
    if !books.is_empty() {
        let rows: Vec<(i64, bool, f64, f64)> = books
            .iter()
            .flat_map(|d| {
                let side = |bid: bool, l: &[(f64, f64)]| -> Vec<_> {
                    l.iter().map(|&(p, q)| (d.time_ms, bid, p, q)).collect()
                };
                [side(true, &d.bids), side(false, &d.asks)].concat()
            })
            .collect();
        write(
            &with_ending(stem, ".book.parquet"),
            vec![
                (time_field(), times(rows.iter().map(|r| r.0).collect())),
                (
                    Field::new("bid", DataType::Boolean, false),
                    Arc::new(BooleanArray::from_iter(rows.iter().map(|r| Some(r.1)))),
                ),
                float("price", rows.iter().map(|r| r.2)),
                float("size", rows.iter().map(|r| r.3)),
            ],
            estimated,
        )?;
    }
    write(
        &with_ending(stem, ".trades.parquet"),
        vec![
            (
                time_field(),
                times(trades.iter().map(|t| t.time_ms).collect()),
            ),
            float("price", trades.iter().map(|t| t.price)),
            float("size", trades.iter().map(|t| t.size)),
            (
                Field::new("buy", DataType::Boolean, false),
                Arc::new(BooleanArray::from_iter(trades.iter().map(|t| Some(t.buy)))),
            ),
        ],
        estimated,
    )
}

fn float(name: &str, v: impl Iterator<Item = f64>) -> (Field, ArrayRef) {
    (
        Field::new(name, DataType::Float64, false),
        Arc::new(Float64Array::from_iter_values(v)),
    )
}

fn write(path: &Path, columns: Vec<(Field, ArrayRef)>, estimated: bool) -> Result<()> {
    let (fields, arrays): (Vec<_>, Vec<_>) = columns.into_iter().unzip();
    let schema = Arc::new(Schema::new(fields));
    let batch = RecordBatch::try_new(schema.clone(), arrays)?;
    let props = WriterProperties::builder()
        .set_compression(Compression::ZSTD(ZstdLevel::try_new(3)?))
        .set_key_value_metadata(Some(vec![KeyValue::new(
            META_ESTIMATED.into(),
            estimated.to_string(),
        )]))
        .build();
    // Written beside the target first: readers never see half a file.
    let tmp = with_ending(path, ".tmp");
    let mut w = ArrowWriter::try_new(File::create(&tmp)?, schema, Some(props))?;
    w.write(&batch)?;
    w.close()?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn batches(path: &Path) -> Result<(Vec<RecordBatch>, bool)> {
    let b = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
    let estimated = b
        .metadata()
        .file_metadata()
        .key_value_metadata()
        .is_some_and(|m| {
            m.iter()
                .any(|kv| kv.key == META_ESTIMATED && kv.value.as_deref() == Some("true"))
        });
    let all = b.build()?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok((all, estimated))
}

fn read_trades(path: &Path) -> Result<(Vec<Trade>, bool)> {
    let (all, estimated) = batches(path)?;
    let mut out = Vec::new();
    for b in &all {
        let t = b.column(0).as_primitive::<TimestampMillisecondType>();
        let (p, s) = (
            b.column(1).as_primitive::<Float64Type>(),
            b.column(2).as_primitive::<Float64Type>(),
        );
        let buy = b.column(3).as_boolean();
        out.extend((0..t.len()).map(|i| Trade {
            time_ms: t.value(i),
            price: p.value(i),
            size: s.value(i),
            buy: buy.value(i),
        }));
    }
    Ok((out, estimated))
}

fn read_books(path: &Path) -> Result<Vec<Depth>> {
    let mut out: Vec<Depth> = Vec::new();
    for b in &batches(path)?.0 {
        let t = b.column(0).as_primitive::<TimestampMillisecondType>();
        let bid = b.column(1).as_boolean();
        let (p, s) = (
            b.column(2).as_primitive::<Float64Type>(),
            b.column(3).as_primitive::<Float64Type>(),
        );
        for i in 0..t.len() {
            // Bids come first in each snapshot, so a bid after an ask starts the next.
            let new = out.last().is_none_or(|d: &Depth| {
                d.time_ms != t.value(i) || (bid.value(i) && !d.asks.is_empty())
            });
            if new {
                out.push(Depth {
                    time_ms: t.value(i),
                    ..Default::default()
                });
            }
            let d = out.last_mut().expect("just made");
            let side = if bid.value(i) {
                &mut d.bids
            } else {
                &mut d.asks
            };
            side.push((p.value(i), s.value(i)));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(time_ms: i64, buy: bool) -> Trade {
        Trade {
            time_ms,
            price: 100.0 + time_ms as f64 / 1e6,
            size: 2.0,
            buy,
        }
    }

    #[test]
    fn a_recording_comes_back_whole_and_a_break_shows_as_a_gap() {
        let dir = tempfile::tempdir().unwrap();
        let s = FlowStore::new(dir.path());
        let mut w = s.record("binance", "BTC/USDT", false, 1_000).unwrap();
        let mut sent = Vec::new();
        for i in 0..2_000 {
            let x = t(1_000 + i * 100, i % 3 == 0);
            w.trade(x).unwrap();
            sent.push(x);
        }
        let book = Depth {
            time_ms: 200_900,
            bids: vec![(99.0, 1.0), (98.0, 2.0)],
            asks: vec![(101.0, 3.0)],
        };
        w.book(book.clone()).unwrap();
        // On disk before the end, in case of a crash.
        let early = s.read("binance", "BTC/USDT", 0, i64::MAX).unwrap();
        assert!(early.trades.len() > 1_500 && early.gaps.is_empty());
        w.finish().unwrap();
        let mut w = s.record("binance", "BTC/USDT", false, 500_000).unwrap();
        w.trade(t(500_500, true)).unwrap();
        // Nothing traded, but the stream was up.
        w.alive(530_000).unwrap();
        w.finish().unwrap();
        sent.push(t(500_500, true));

        let r = s.read("binance", "BTC/USDT", 0, i64::MAX).unwrap();
        assert_eq!(r.trades, sent);
        assert_eq!(r.books, [book]);
        assert_eq!(r.gaps, [(200_900, 500_000)]);
        assert!(!r.estimated);
        // The parts were joined: two files of trades, one book.
        let files = fs::read_dir(s.dir("binance", "BTC/USDT").unwrap())
            .unwrap()
            .count();
        assert_eq!(files, 3);
        let part = s.read("binance", "BTC/USDT", 10_000, 20_000).unwrap();
        assert_eq!(part.trades.len(), 101);
        assert!(part.gaps.is_empty());
        let l = s.list().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].instrument.as_str(), l[0].from_ms, l[0].to_ms),
            ("BTC/USDT", 1_000, 530_000)
        );
    }

    #[test]
    fn estimated_sides_stay_marked() {
        let dir = tempfile::tempdir().unwrap();
        let s = FlowStore::new(dir.path());
        let mut w = s.record("kite", "NSE:RELIANCE", true, 0).unwrap();
        w.trade(t(5, true)).unwrap();
        w.finish().unwrap();
        assert!(s.read("kite", "NSE:RELIANCE", 0, 10).unwrap().estimated);
        assert_eq!(flow_root(Path::new("a/store")), Path::new("a/store-flow"));
    }
}
