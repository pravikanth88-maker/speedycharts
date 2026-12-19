//! Reading bar files from elsewhere: CSV (any delimiter, common column names and time
//! formats), Parquet (see [`crate::bars`]) and SpeedyCharts JSON (the dev format in
//! `data/bars`). Rows that cannot be read are counted and skipped, never guessed.

use crate::bars::{read_file, sorted_unique};
use crate::{Result, SeriesMeta, err};
use speedycharts_model::Bars;
use speedycharts_model::time::days_from_civil;
use std::path::Path;

/// What a file held.
#[derive(Debug, Default)]
pub struct Imported {
    /// Sorted by time, one bar per time.
    pub bars: Bars,
    pub meta: SeriesMeta,
    /// Facts the file itself states (JSON files do), if any.
    pub symbol: Option<String>,
    pub source: Option<String>,
    pub timeframe: Option<String>,
    /// Rows skipped because a time or price could not be read.
    pub skipped: usize,
    /// Rows dropped because a later row had the same time.
    pub duplicates: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ImportOptions {
    /// Offset of times written without a zone ("2024-01-02 09:15"), in seconds added to
    /// UTC (IST = 19800). Dates without a time are taken as that day in UTC.
    pub utc_offset_secs: i64,
}

/// Read a bar file, picking the format by extension (.csv/.txt/.tsv, .parquet, .json).
pub fn import_file(path: &Path, opts: ImportOptions) -> Result<Imported> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut im = match ext.as_str() {
        "csv" | "txt" | "tsv" => csv_file(path, opts)?,
        "parquet" | "pq" => {
            let (bars, meta) = read_file(path)?;
            Imported {
                bars,
                meta,
                ..Default::default()
            }
        }
        "json" => json_file(path)?,
        _ => {
            return err(format!(
                "{}: unknown file type (csv, parquet or json)",
                path.display()
            ));
        }
    };
    let before = im.bars.len();
    im.bars = sorted_unique(&im.bars);
    im.duplicates = before - im.bars.len();
    if im.timeframe.is_none() {
        im.timeframe = guess_timeframe(&im.bars.time);
    }
    Ok(im)
}

/// Integer epoch time to seconds, by magnitude: seconds, ms, µs or ns.
pub fn epoch_to_secs(v: i64) -> i64 {
    match v.unsigned_abs() {
        0..100_000_000_000 => v,
        100_000_000_000..100_000_000_000_000 => v.div_euclid(1_000),
        100_000_000_000_000..100_000_000_000_000_000 => v.div_euclid(1_000_000),
        _ => v.div_euclid(1_000_000_000),
    }
}

/// Parse a time: epoch integers (s/ms/µs/ns), or a date `YYYY-MM-DD`, `YYYY/MM/DD`,
/// `YYYYMMDD` or `DD-MM-YYYY`, optionally followed (after a space or `T`) by
/// `HH:MM[:SS[.fff]]` and a zone (`Z`, `+05:30`, `+0530`). Times without a zone are
/// local at `offset` seconds east of UTC; dates without a time are UTC days.
pub fn parse_time(s: &str, offset: i64) -> Option<i64> {
    let s = s.trim().trim_matches('"');
    if s.is_empty() {
        return None;
    }
    if s.len() != 8 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-') && !s[1..].contains('-') {
        return s.parse::<i64>().ok().map(epoch_to_secs);
    }
    let (date, rest) = match s.find(['T', ' ']) {
        Some(i) => (&s[..i], s[i + 1..].trim()),
        None => (s, ""),
    };
    let (y, m, d) = parse_date(date)?;
    let days = days_from_civil(y, m, d);
    if rest.is_empty() {
        return Some(days * 86_400);
    }
    // Split off a zone.
    let (clock, zone) = match rest.rfind(['Z', 'z', '+', '-']) {
        Some(i) => (&rest[..i], Some(&rest[i..])),
        None => (rest, None),
    };
    let mut parts = clock.trim().split(':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    let mi: i64 = parts.next()?.trim().parse().ok()?;
    let sec: f64 = parts.next().map_or(Some(0.0), |x| x.trim().parse().ok())?;
    if !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0.0..61.0).contains(&sec) {
        return None;
    }
    let local = days * 86_400 + h * 3600 + mi * 60 + sec.floor() as i64;
    let off = match zone {
        None => offset,
        Some(z) if z.eq_ignore_ascii_case("z") => 0,
        Some(z) => {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let digits: String = z[1..].chars().filter(char::is_ascii_digit).collect();
            if digits.len() != 4 && digits.len() != 2 {
                return None;
            }
            let hh: i64 = digits[..2].parse().ok()?;
            let mm: i64 = digits
                .get(2..)
                .filter(|x| !x.is_empty())
                .map_or(Some(0), |x| x.parse().ok())?;
            sign * (hh * 3600 + mm * 60)
        }
    };
    Some(local - off)
}

fn parse_date(s: &str) -> Option<(i32, u32, u32)> {
    let s = s.trim();
    let (y, m, d) = if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        (
            s[..4].parse().ok()?,
            s[4..6].parse().ok()?,
            s[6..].parse().ok()?,
        )
    } else {
        let p: Vec<&str> = s.split(['-', '/', '.']).collect();
        if p.len() != 3 {
            return None;
        }
        if p[0].len() == 4 {
            (p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?)
        } else if p[2].len() == 4 {
            // Day first (Indian and European order).
            (p[2].parse().ok()?, p[1].parse().ok()?, p[0].parse().ok()?)
        } else {
            return None;
        }
    };
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// "1m", "5m", "1h", "1d", "1w", "1M" from the most common spacing of bar times.
pub fn guess_timeframe(time: &[i64]) -> Option<String> {
    if time.len() < 2 {
        return None;
    }
    let mut diffs: Vec<i64> = time
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| d > 0)
        .collect();
    diffs.sort_unstable();
    let d = *diffs.get(diffs.len() / 4)?; // lower quartile: robust to weekends and gaps
    Some(match d {
        d if d >= 28 * 86_400 => "1M".into(),
        d if d >= 7 * 86_400 => "1w".into(),
        d if d >= 86_400 => format!("{}d", d / 86_400),
        d if d >= 3600 && d % 3600 == 0 => format!("{}h", d / 3600),
        d if d >= 60 && d % 60 == 0 => format!("{}m", d / 60),
        d => format!("{d}s"),
    })
}

fn csv_file(path: &Path, opts: ImportOptions) -> Result<Imported> {
    let text = std::fs::read_to_string(path)?;
    let first = text.lines().next().unwrap_or("");
    let delim = b",;\t|"
        .iter()
        .copied()
        .max_by_key(|&c| first.bytes().filter(|&b| b == c).count())
        .unwrap_or(b',');
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr
        .headers()?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
        .collect();
    let find = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
    let date_col = find(&["date", "day"]);
    let clock_col = find(&["time", "clock"]);
    let stamp_col = find(&[
        "timestamp",
        "datetime",
        "date_time",
        "ts",
        "unix",
        "open_time",
    ]);
    // A "time" column alone may hold whole timestamps.
    let (tcol, extra) = match (stamp_col, date_col, clock_col) {
        (Some(t), _, _) => (t, None),
        (None, Some(d), Some(c)) => (d, Some(c)),
        (None, Some(d), None) => (d, None),
        (None, None, Some(c)) => (c, None),
        _ => {
            return err(format!(
                "{}: no time or date column in {headers:?}",
                path.display()
            ));
        }
    };
    let col = |names: &[&str], what: &str| {
        find(names)
            .ok_or_else(|| crate::StoreError(format!("{}: no {what} column", path.display())))
    };
    let o = col(&["open", "o"], "open")?;
    let h = col(&["high", "h"], "high")?;
    let l = col(&["low", "l"], "low")?;
    let c = col(&["close", "c", "last", "ltp"], "close")?;
    let v = find(&["volume", "vol", "v", "qty", "quantity"]);
    let mut im = Imported::default();
    for row in rdr.records() {
        let row = row?;
        let field = |i: usize| row.get(i).unwrap_or("");
        let when = match extra {
            Some(cc) => format!("{} {}", field(tcol), field(cc)),
            None => field(tcol).to_string(),
        };
        let num = |i: usize| {
            field(i)
                .replace(',', "")
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
        };
        let (Some(t), Some(op), Some(hi), Some(lo), Some(cl)) = (
            parse_time(&when, opts.utc_offset_secs),
            num(o),
            num(h),
            num(l),
            num(c),
        ) else {
            im.skipped += 1;
            continue;
        };
        let vol = v.and_then(num).unwrap_or(0.0);
        im.bars.push(t, op, hi, lo, cl, vol);
    }
    im.meta.utc_offset_secs = opts.utc_offset_secs;
    Ok(im)
}

fn json_file(path: &Path) -> Result<Imported> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let arr = |k: &str| -> Result<Vec<f64>> {
        v.get(k)
            .and_then(|x| x.as_array())
            .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())
            .ok_or_else(|| crate::StoreError(format!("{}: no '{k}' array", path.display())))
    };
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let (t, o, h, l, c) = (
        arr("time")?,
        arr("open")?,
        arr("high")?,
        arr("low")?,
        arr("close")?,
    );
    let vol = arr("volume").unwrap_or_else(|_| vec![0.0; t.len()]);
    let n = [o.len(), h.len(), l.len(), c.len(), vol.len()]
        .into_iter()
        .fold(t.len(), usize::min);
    let mut im = Imported::default();
    for i in 0..n {
        if [t[i], o[i], h[i], l[i], c[i]]
            .iter()
            .any(|x| !x.is_finite())
        {
            im.skipped += 1;
            continue;
        }
        im.bars
            .push(epoch_to_secs(t[i] as i64), o[i], h[i], l[i], c[i], vol[i]);
    }
    let exchange = s("exchange").unwrap_or_default();
    im.meta = SeriesMeta {
        utc_offset_secs: v
            .get("utcOffsetSecs")
            .and_then(|x| x.as_i64())
            .unwrap_or(match exchange.as_str() {
                "NSE" | "BSE" | "MCX" | "NFO" | "BFO" | "CDS" => 19_800,
                _ => 0,
            }),
        exchange,
    };
    im.symbol = s("symbol");
    im.source = s("source");
    im.timeframe = s("interval");
    Ok(im)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IST: i64 = 19_800;

    #[test]
    fn times() {
        let day = days_from_civil(2024, 1, 2) * 86_400;
        assert_eq!(parse_time("2024-01-02", IST), Some(day));
        assert_eq!(parse_time("02-01-2024", IST), Some(day));
        assert_eq!(parse_time("20240102", IST), Some(day));
        assert_eq!(
            parse_time("2024/01/02 09:15", IST),
            Some(day + 9 * 3600 + 900 - IST)
        );
        assert_eq!(
            parse_time("2024-01-02T09:15:00+05:30", 0),
            Some(day + 9 * 3600 + 900 - IST)
        );
        assert_eq!(
            parse_time("2024-01-02T09:15:00+0530", 0),
            Some(day + 9 * 3600 + 900 - IST)
        );
        assert_eq!(
            parse_time("2024-01-02 03:45:00Z", IST),
            Some(day + 3 * 3600 + 2700)
        );
        assert_eq!(
            parse_time("2024-01-02 03:45:30.250-01:00", 0),
            Some(day + 4 * 3600 + 2730)
        );
        assert_eq!(parse_time("1704153600", 0), Some(1_704_153_600));
        assert_eq!(parse_time("1704153600000", 0), Some(1_704_153_600));
        assert_eq!(parse_time("2024-13-02", 0), None);
        assert_eq!(parse_time("2024-01-02 25:00", 0), None);
        assert_eq!(parse_time("yesterday", 0), None);
    }

    #[test]
    fn timeframes() {
        let mins: Vec<i64> = (0..100).map(|i| i * 60).collect();
        assert_eq!(guess_timeframe(&mins).as_deref(), Some("1m"));
        // Weekdays only still reads as daily.
        let days: Vec<i64> = (0..100).filter(|d| d % 7 < 5).map(|d| d * 86_400).collect();
        assert_eq!(guess_timeframe(&days).as_deref(), Some("1d"));
        let h: Vec<i64> = (0..50).map(|i| i * 3600).collect();
        assert_eq!(guess_timeframe(&h).as_deref(), Some("1h"));
        assert_eq!(guess_timeframe(&[5]), None);
    }

    #[test]
    fn csv_with_split_date_and_time_and_bad_rows() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.csv");
        std::fs::write(
            &p,
            "\u{feff}Date;Time;Open;High;Low;Close;Volume\n\
             02-01-2024;09:16;101;103;100;102;1,500\n\
             02-01-2024;09:15;100;101;99;100.5;1000\n\
             02-01-2024;bad;1;1;1;1;1\n\
             02-01-2024;09:16;101;104;100;103;1600\n",
        )
        .unwrap();
        let im = import_file(
            &p,
            ImportOptions {
                utc_offset_secs: IST,
            },
        )
        .unwrap();
        assert_eq!(im.skipped, 1);
        assert_eq!(im.duplicates, 1);
        assert_eq!(im.bars.len(), 2);
        let t0 = days_from_civil(2024, 1, 2) * 86_400 + 9 * 3600 + 900 - IST;
        assert_eq!(im.bars.time, vec![t0, t0 + 60]);
        assert_eq!(im.bars.close, vec![100.5, 103.0]); // the later duplicate wins
        assert_eq!(im.bars.volume[0], 1000.0);
        assert_eq!(im.timeframe.as_deref(), Some("1m"));
        assert_eq!(im.meta.utc_offset_secs, IST);
    }

    #[test]
    fn csv_with_epoch_millis_and_short_names() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("y.csv");
        std::fs::write(
            &p,
            "timestamp,o,h,l,c\n1704153600000,1,2,0.5,1.5\n1704153660000,1.5,2,1,1.8\n",
        )
        .unwrap();
        let im = import_file(&p, ImportOptions::default()).unwrap();
        assert_eq!(im.bars.time, vec![1_704_153_600, 1_704_153_660]);
        assert_eq!(im.bars.volume, vec![0.0, 0.0]);
    }

    #[test]
    fn json_dev_format() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("z.json");
        std::fs::write(
            &p,
            r#"{"symbol":"INFY","exchange":"NSE","interval":"1d","source":"kite",
                "time":[86400,0],"open":[2,1],"high":[2,1],"low":[2,1],"close":[2,1],"volume":[5,4]}"#,
        )
        .unwrap();
        let im = import_file(&p, ImportOptions::default()).unwrap();
        assert_eq!(im.symbol.as_deref(), Some("INFY"));
        assert_eq!(im.timeframe.as_deref(), Some("1d"));
        assert_eq!(im.meta.utc_offset_secs, IST);
        assert_eq!(im.bars.time, vec![0, 86_400]);
    }
}
