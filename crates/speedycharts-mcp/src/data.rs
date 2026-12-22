//! Series from the local store: find one by symbol, load a window of it, resample to a
//! longer interval when the store has only shorter bars, and format its times.

use speedycharts_feed::{Interval, Session, resample};
use speedycharts_model::Bars;
use speedycharts_model::time::{Date, days_from_civil, hhmm};
use speedycharts_store::{BarStore, ParquetBarStore, SeriesKey, SeriesSummary};

/// A loaded series: bars in time order (seconds, UTC) and how to read them.
#[derive(Debug)]
pub struct Series {
    pub symbol: String,
    pub source: String,
    pub exchange: String,
    /// The interval shown ("1d", "1h"), which may be resampled from `native`.
    pub timeframe: String,
    pub native: String,
    pub utc_offset: i64,
    pub bars: Bars,
}

impl Series {
    pub fn intraday(&self) -> bool {
        secs_of(&self.timeframe).is_some_and(|s| s < 86_400)
    }

    /// "2026-12-18" for daily and longer bars, "2026-12-18 09:15" (exchange time) for intraday.
    pub fn fmt_time(&self, t: i64) -> String {
        let d = Date::from_unix(t, self.utc_offset);
        let day = format!("{:04}-{:02}-{:02}", d.year, d.month, d.day);
        if self.intraday() {
            format!("{day} {}", hhmm(t, self.utc_offset))
        } else {
            day
        }
    }

    /// The bars with `from <= time <= to`, then the last `limit` of those.
    pub fn window(&self, from: Option<i64>, to: Option<i64>, limit: usize) -> (usize, usize) {
        let t = &self.bars.time;
        let a = from.map_or(0, |f| t.partition_point(|&x| x < f));
        let b = to.map_or(t.len(), |e| t.partition_point(|&x| x <= e));
        let b = b.max(a);
        (b.saturating_sub(limit).max(a), b)
    }
}

/// Seconds in an interval, approximately for weeks and months (used to compare intervals).
pub fn secs_of(tf: &str) -> Option<i64> {
    Some(match Interval::parse(tf)? {
        Interval::Seconds(n) => n as i64,
        Interval::Minutes(n) => n as i64 * 60,
        Interval::Hours(n) => n as i64 * 3600,
        Interval::Days(n) => n as i64 * 86_400,
        Interval::Weeks(n) => n as i64 * 7 * 86_400,
        Interval::Months(n) => n as i64 * 30 * 86_400,
    })
}

/// Parse "YYYY-MM-DD" (start of that day, exchange time) or Unix seconds.
pub fn parse_time(s: &str, utc_offset: i64, end_of_day: bool) -> Result<i64, String> {
    let s = s.trim();
    if let Ok(n) = s.parse::<i64>() {
        return Ok(n);
    }
    let p: Vec<&str> = s.split('-').collect();
    let bad = || format!("bad date '{s}': use YYYY-MM-DD or Unix seconds");
    if p.len() != 3 {
        return Err(bad());
    }
    let (y, m, d) = (
        p[0].parse::<i32>().map_err(|_| bad())?,
        p[1].parse::<u32>().map_err(|_| bad())?,
        p[2].parse::<u32>().map_err(|_| bad())?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(bad());
    }
    let start = days_from_civil(y, m, d) * 86_400 - utc_offset;
    Ok(if end_of_day { start + 86_399 } else { start })
}

pub struct Store {
    inner: Box<dyn BarStore + Send + Sync>,
    /// Where it is, for messages.
    place: String,
}

impl Store {
    /// The Parquet files in a folder.
    pub fn new(root: std::path::PathBuf) -> Self {
        Self {
            place: root.display().to_string(),
            inner: Box::new(ParquetBarStore::new(root)),
        }
    }

    /// Wherever this computer keeps its bars.
    pub fn open() -> Result<Self, String> {
        if !speedycharts_store_clickhouse::configured() {
            return Ok(Self::new(speedycharts_store::default_root()));
        }
        Ok(Self {
            place: "the ClickHouse server".into(),
            inner: speedycharts_store_clickhouse::open().map_err(|e| e.to_string())?,
        })
    }

    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn list(&self) -> Result<Vec<SeriesSummary>, String> {
        let mut l = self
            .inner
            .list()
            .map_err(|e| format!("could not list the store at {}: {e}", self.place))?;
        l.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(l)
    }

    /// Load `symbol` at `timeframe` (default: daily if stored, else its longest stored
    /// interval). Without stored bars at that interval, the nearest shorter stored
    /// interval is resampled.
    pub fn load(
        &self,
        symbol: &str,
        timeframe: Option<&str>,
        source: Option<&str>,
    ) -> Result<Series, String> {
        let all = self.list()?;
        let sym = symbol.trim();
        let mine: Vec<&SeriesSummary> = all
            .iter()
            .filter(|s| s.key.instrument.eq_ignore_ascii_case(sym))
            .filter(|s| source.is_none_or(|src| s.key.source.eq_ignore_ascii_case(src)))
            .collect();
        if mine.is_empty() {
            let near: Vec<&str> = all
                .iter()
                .map(|s| s.key.instrument.as_str())
                .filter(|i| i.to_ascii_uppercase().contains(&sym.to_ascii_uppercase()))
                .take(10)
                .collect();
            return Err(if near.is_empty() {
                format!("no series named '{sym}' in the store (list_series shows what is there)")
            } else {
                format!(
                    "no series named '{sym}'; similar: {}",
                    dedup(near).join(", ")
                )
            });
        }
        let want = match timeframe.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => t.to_string(),
            None if mine.iter().any(|s| s.key.timeframe == "1d") => "1d".to_string(),
            None => mine
                .iter()
                .max_by_key(|s| secs_of(&s.key.timeframe).unwrap_or(0))
                .unwrap()
                .key
                .timeframe
                .clone(),
        };
        let want_secs = secs_of(&want).ok_or(format!(
            "bad timeframe '{want}': use 1m, 5m, 15m, 1h, 1d, 1w or 1M"
        ))?;
        let pick = mine
            .iter()
            .filter(|s| secs_of(&s.key.timeframe).is_some_and(|x| x <= want_secs))
            .max_by_key(|s| secs_of(&s.key.timeframe).unwrap_or(0))
            .ok_or_else(|| {
                let have: Vec<&str> = mine.iter().map(|s| s.key.timeframe.as_str()).collect();
                format!(
                    "{sym} has no bars at {want} or shorter (stored: {})",
                    have.join(", ")
                )
            })?;
        let key: &SeriesKey = &pick.key;
        let bars = self
            .inner
            .read(key, None, None)
            .map_err(|e| format!("could not read {sym} {}: {e}", key.timeframe))?;
        let meta = &pick.meta;
        let bars = if key.timeframe == want {
            bars
        } else {
            let iv = Interval::parse(&want).unwrap();
            // Daily bars are stamped at midnight: resample them in an all-day session.
            let session = if secs_of(&key.timeframe).unwrap_or(0) < 86_400
                && meta.exchange.eq_ignore_ascii_case("NSE")
            {
                Session::nse()
            } else {
                Session::always(meta.utc_offset_secs)
            };
            resample(&bars, iv, &session)
        };
        Ok(Series {
            symbol: key.instrument.clone(),
            source: key.source.clone(),
            exchange: meta.exchange.clone(),
            timeframe: want,
            native: key.timeframe.clone(),
            utc_offset: meta.utc_offset_secs,
            bars,
        })
    }
}

fn dedup(mut v: Vec<&str>) -> Vec<&str> {
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use speedycharts_store::SeriesMeta;

    /// A store with RELIANCE daily (300 bars) and 1-minute bars (two sessions).
    pub fn sample_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let st = ParquetBarStore::new(dir.path());
        let meta = SeriesMeta {
            exchange: "NSE".into(),
            utc_offset_secs: 19_800,
        };
        let mut d = Bars::default();
        let day0 = days_from_civil(2025, 1, 1) * 86_400 - 19_800;
        for i in 0..300 {
            let c = 1000.0 + (i as f64 * 0.21).sin() * 40.0 + i as f64;
            d.push(
                day0 + i * 86_400,
                c - 3.0,
                c + 8.0,
                c - 9.0,
                c,
                1e6 + i as f64,
            );
        }
        st.write(&SeriesKey::new("kite", "RELIANCE", "1d"), &meta, &d)
            .unwrap();
        let mut m = Bars::default();
        for day in 0..2 {
            let open = days_from_civil(2026, 12, 17 + day) * 86_400 + 9 * 3600 + 15 * 60 - 19_800;
            for k in 0..375 {
                let c = 1200.0 + k as f64 * 0.1;
                m.push(open + k * 60, c, c + 0.5, c - 0.5, c + 0.2, 100.0);
            }
        }
        st.write(&SeriesKey::new("kite", "RELIANCE", "1m"), &meta, &m)
            .unwrap();
        let store = Store::new(dir.path().to_path_buf());
        (dir, store)
    }

    #[test]
    fn finds_daily_by_default_and_resamples_minutes_to_hours() {
        let (_d, s) = sample_store();
        let daily = s.load("reliance", None, None).unwrap();
        assert_eq!((daily.timeframe.as_str(), daily.bars.len()), ("1d", 300));
        assert_eq!(daily.fmt_time(daily.bars.time[0]), "2025-01-01");
        let hourly = s.load("RELIANCE", Some("1h"), None).unwrap();
        assert_eq!(hourly.native, "1m");
        // 09:15-15:30 is 7 hourly bars a session (the first starts at 09:15)
        assert_eq!(hourly.bars.len(), 14);
        assert_eq!(hourly.fmt_time(hourly.bars.time[0]), "2026-12-17 09:15");
        let weekly = s.load("RELIANCE", Some("1w"), None).unwrap();
        assert_eq!(weekly.native, "1d");
        assert!(weekly.bars.len() < 50);
    }

    #[test]
    fn explains_unknown_symbols_and_intervals() {
        let (_d, s) = sample_store();
        assert!(
            s.load("RELI", None, None)
                .unwrap_err()
                .contains("similar: RELIANCE")
        );
        assert!(
            s.load("RELIANCE", Some("30s"), None)
                .unwrap_err()
                .contains("no bars at 30s")
        );
        assert!(
            s.load("RELIANCE", Some("x"), None)
                .unwrap_err()
                .contains("bad timeframe")
        );
    }

    #[test]
    fn dates_and_windows() {
        let (_d, s) = sample_store();
        let daily = s.load("RELIANCE", None, None).unwrap();
        let from = parse_time("2025-02-01", 19_800, false).unwrap();
        let to = parse_time("2025-02-10", 19_800, true).unwrap();
        let (a, b) = daily.window(Some(from), Some(to), 100);
        assert_eq!(b - a, 10);
        assert_eq!(daily.fmt_time(daily.bars.time[a]), "2025-02-01");
        let (a, b) = daily.window(None, None, 20);
        assert_eq!((a, b), (280, 300));
        assert!(parse_time("2025-13-01", 0, false).is_err());
    }
}
