//! NSE bhavcopy: the exchange's own daily price files, from its public archive.
//!
//! Two published formats per segment:
//! - old: `content/historical/EQUITIES/YYYY/MON/cmDDMONYYYYbhav.csv.zip` (to 2024-07-05),
//!   and `.../DERIVATIVES/.../foDDMONYYYYbhav.csv.zip` for F&O;
//! - UDiFF: `content/cm/BhavCopy_NSE_CM_0_0_0_YYYYMMDD_F_0000.csv.zip` (from 2024-07-08),
//!   and `content/fo/BhavCopy_NSE_FO_...` for F&O.
//!
//! Equities become one daily series per symbol (source `nse`); futures one per contract
//! (source `nse-fo`, named like `NIFTY26DECFUT`). Prices are as traded: not adjusted for
//! splits or bonuses. Options are not imported (tens of thousands of contracts a day).

use crate::{Batch, Error, IST, Result, USER_AGENT, day_time, err, futures_name};
use chrono::{Datelike, Duration, NaiveDate, Weekday};
use speedycharts_store::{BarStore, SeriesMeta};
use std::io::Read;
use std::time::{Duration as StdDuration, Instant};

const BASE: &str = "https://nsearchives.nseindia.com";
/// Stay well under any rate limit: one file every 0.4 s.
const MIN_INTERVAL: StdDuration = StdDuration::from_millis(400);

/// Which file: capital market (equities) or equity derivatives (futures).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Equities,
    Futures,
}

impl Segment {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "cm" | "eq" | "equities" | "equity" => Some(Segment::Equities),
            "fo" | "fut" | "futures" | "derivatives" => Some(Segment::Futures),
            _ => None,
        }
    }

    /// The store source the segment's series are written under.
    pub fn source(self) -> &'static str {
        match self {
            Segment::Equities => "nse",
            Segment::Futures => "nse-fo",
        }
    }

    /// The first trading day with a file.
    pub fn first_day(self) -> NaiveDate {
        match self {
            Segment::Equities => NaiveDate::from_ymd_opt(1994, 11, 3).unwrap(),
            Segment::Futures => NaiveDate::from_ymd_opt(2000, 6, 12).unwrap(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Old,
    Udiff,
}

fn udiff_from() -> NaiveDate {
    NaiveDate::from_ymd_opt(2024, 7, 8).unwrap()
}

pub fn url(seg: Segment, date: NaiveDate, f: Format) -> String {
    let mon = date.format("%b").to_string().to_uppercase();
    let (y, d) = (date.year(), date.day());
    match (seg, f) {
        (Segment::Equities, Format::Old) => {
            format!("{BASE}/content/historical/EQUITIES/{y}/{mon}/cm{d:02}{mon}{y}bhav.csv.zip")
        }
        (Segment::Futures, Format::Old) => {
            format!("{BASE}/content/historical/DERIVATIVES/{y}/{mon}/fo{d:02}{mon}{y}bhav.csv.zip")
        }
        (Segment::Equities, Format::Udiff) => format!(
            "{BASE}/content/cm/BhavCopy_NSE_CM_0_0_0_{}_F_0000.csv.zip",
            date.format("%Y%m%d")
        ),
        (Segment::Futures, Format::Udiff) => format!(
            "{BASE}/content/fo/BhavCopy_NSE_FO_0_0_0_{}_F_0000.csv.zip",
            date.format("%Y%m%d")
        ),
    }
}

/// One daily bar of one instrument, from a bhavcopy row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub date: NaiveDate,
    /// Equity symbol, or the futures contract name (`NIFTY26DECFUT`).
    pub instrument: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// Shares for equities, contracts for futures.
    pub volume: f64,
}

fn num(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}

/// Dates as NSE writes them: `2026-12-17`, `01-JUN-2004`, `1-Jun-2004`, `13-JUL-20`.
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d);
    }
    let mut p: Vec<String> = s.split('-').map(String::from).collect();
    if p.len() != 3 || p[1].len() != 3 {
        return None;
    }
    let m = p[1].to_lowercase();
    p[1] = m[..1].to_uppercase() + &m[1..];
    if p[2].len() == 2 {
        let y: i32 = p[2].parse().ok()?;
        p[2] = (if y < 70 { 2000 + y } else { 1900 + y }).to_string();
    }
    NaiveDate::parse_from_str(&p.join("-"), "%d-%b-%Y").ok()
}

/// Equity series kept: the main board (EQ), trade-for-trade (BE, BZ) and the SME
/// boards (SM, ST). Bonds, ETFs' odd series and the like are left out.
const EQUITY_SERIES: &[&str] = &["EQ", "BE", "BZ", "SM", "ST"];

fn reader(csv: &[u8]) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(csv)
}

/// Parse an equities (capital market) bhavcopy CSV of either format.
pub fn parse_equities(csv: &[u8]) -> Result<Vec<Row>> {
    let mut rdr = reader(csv);
    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.to_string()).collect();
    let col = |n: &str| headers.iter().position(|h| h.eq_ignore_ascii_case(n));
    let names: [&str; 8] = if col("TckrSymb").is_some() {
        [
            "TradDt",
            "TckrSymb",
            "SctySrs",
            "OpnPric",
            "HghPric",
            "LwPric",
            "ClsPric",
            "TtlTradgVol",
        ]
    } else if col("SYMBOL").is_some() {
        [
            "TIMESTAMP",
            "SYMBOL",
            "SERIES",
            "OPEN",
            "HIGH",
            "LOW",
            "CLOSE",
            "TOTTRDQTY",
        ]
    } else {
        return err(format!("not an NSE equities bhavcopy (header {headers:?})"));
    };
    let idx = names
        .iter()
        .map(|n| col(n).ok_or_else(|| Error(format!("bhavcopy has no {n} column"))))
        .collect::<Result<Vec<usize>>>()?;
    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let get = |i: usize| rec.get(idx[i]).unwrap_or("").trim();
        if !EQUITY_SERIES.contains(&get(2)) || get(1).is_empty() {
            continue;
        }
        let Some(date) = parse_date(get(0)) else {
            return err(format!("bad date '{}' for {}", get(0), get(1)));
        };
        out.push(Row {
            date,
            instrument: get(1).to_string(),
            open: num(get(3)),
            high: num(get(4)),
            low: num(get(5)),
            close: num(get(6)),
            volume: num(get(7)).max(0.0),
        });
    }
    Ok(out)
}

/// Parse an F&O bhavcopy CSV of either format; futures rows only.
pub fn parse_futures(csv: &[u8]) -> Result<Vec<Row>> {
    let mut rdr = reader(csv);
    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.to_string()).collect();
    let col = |n: &str| headers.iter().position(|h| h.eq_ignore_ascii_case(n));
    let (names, futures): ([&str; 9], &[&str]) = if col("TckrSymb").is_some() {
        (
            [
                "TradDt",
                "FinInstrmTp",
                "TckrSymb",
                "XpryDt",
                "OpnPric",
                "HghPric",
                "LwPric",
                "ClsPric",
                "TtlTradgVol",
            ],
            &["IDF", "STF"],
        )
    } else if col("INSTRUMENT").is_some() {
        (
            [
                "TIMESTAMP",
                "INSTRUMENT",
                "SYMBOL",
                "EXPIRY_DT",
                "OPEN",
                "HIGH",
                "LOW",
                "CLOSE",
                "CONTRACTS",
            ],
            &["FUTIDX", "FUTSTK"],
        )
    } else {
        return err(format!("not an NSE F&O bhavcopy (header {headers:?})"));
    };
    let idx = names
        .iter()
        .map(|n| col(n).ok_or_else(|| Error(format!("bhavcopy has no {n} column"))))
        .collect::<Result<Vec<usize>>>()?;
    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let get = |i: usize| rec.get(idx[i]).unwrap_or("").trim();
        if !futures.contains(&get(1)) || get(2).is_empty() {
            continue;
        }
        let (Some(date), Some(expiry)) = (parse_date(get(0)), parse_date(get(3))) else {
            return err(format!("bad date in row for {}", get(2)));
        };
        out.push(Row {
            date,
            instrument: futures_name(get(2), expiry),
            open: num(get(4)),
            high: num(get(5)),
            low: num(get(6)),
            close: num(get(7)),
            volume: num(get(8)).max(0.0),
        });
    }
    Ok(out)
}

/// The first CSV inside a zip.
pub fn unzip_csv(zip: &[u8]) -> Result<Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        if f.name()?.to_ascii_lowercase().ends_with(".csv") {
            let mut v = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut v)?;
            return Ok(v);
        }
    }
    err("the zip has no CSV in it")
}

/// Parse a bhavcopy file (zip or CSV, either segment, either format).
pub fn parse_file(bytes: &[u8]) -> Result<(Segment, Vec<Row>)> {
    let csv = if bytes.starts_with(b"PK") {
        unzip_csv(bytes)?
    } else {
        bytes.to_vec()
    };
    let head = String::from_utf8_lossy(&csv[..csv.len().min(512)]).to_ascii_uppercase();
    if head.contains("FININSTRMTP") && head.contains("XPRYDT") {
        // UDiFF: both segments share columns; F&O rows have an expiry.
        let fo = parse_futures(&csv)?;
        if !fo.is_empty() {
            return Ok((Segment::Futures, fo));
        }
        return Ok((Segment::Equities, parse_equities(&csv)?));
    }
    if head.contains("INSTRUMENT") && head.contains("EXPIRY_DT") {
        return Ok((Segment::Futures, parse_futures(&csv)?));
    }
    Ok((Segment::Equities, parse_equities(&csv)?))
}

/// Polite downloads from the NSE archive.
pub struct Downloader {
    http: reqwest::blocking::Client,
    last: Option<Instant>,
}

impl Downloader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            http: reqwest::blocking::Client::builder()
                .connect_timeout(StdDuration::from_secs(10))
                .timeout(StdDuration::from_secs(30))
                .user_agent(USER_AGENT)
                .build()?,
            last: None,
        })
    }

    /// The day's file, or None when there is none (a holiday, or not yet published).
    pub fn fetch(&mut self, seg: Segment, date: NaiveDate) -> Result<Option<Vec<u8>>> {
        let order = if date >= udiff_from() {
            [Format::Udiff, Format::Old]
        } else {
            [Format::Old, Format::Udiff]
        };
        for f in order {
            if let Some(b) = self.get(&url(seg, date, f))? {
                return Ok(Some(b));
            }
        }
        Ok(None)
    }

    fn get(&mut self, url: &str) -> Result<Option<Vec<u8>>> {
        let waits = [2u64, 5, 15];
        let mut last_err = String::new();
        for attempt in 0..=waits.len() {
            if attempt > 0 {
                std::thread::sleep(StdDuration::from_secs(waits[attempt - 1]));
            }
            if let Some(t) = self.last
                && t.elapsed() < MIN_INTERVAL
            {
                std::thread::sleep(MIN_INTERVAL - t.elapsed());
            }
            self.last = Some(Instant::now());
            match self.http.get(url).send() {
                Ok(r) if r.status().as_u16() == 404 => return Ok(None),
                Ok(r) if r.status().is_success() => {
                    let b = r.bytes()?.to_vec();
                    // NSE answers some missing files with an HTML page.
                    return Ok(b.starts_with(b"PK").then_some(b));
                }
                Ok(r) => {
                    last_err = format!("HTTP {}", r.status());
                    let s = r.status().as_u16();
                    if !(r.status().is_server_error() || s == 429 || s == 403) {
                        break;
                    }
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        err(format!("{url}: {last_err}"))
    }
}

/// What an import did.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Summary {
    /// Weekdays tried, and those with a file.
    pub days: usize,
    pub files: usize,
    pub series: usize,
    pub bars: usize,
    /// Days whose download failed, with the reason.
    pub errors: Vec<(String, String)>,
}

/// The store metadata for NSE series.
pub fn meta() -> SeriesMeta {
    SeriesMeta {
        exchange: "NSE".into(),
        utc_offset_secs: IST,
    }
}

/// Download the segment's files for every weekday in `from..=to` and merge the bars into
/// the store. `progress(date, done, total)` is called before each day.
pub fn import_range(
    store: &dyn BarStore,
    seg: Segment,
    from: NaiveDate,
    to: NaiveDate,
    mut progress: impl FnMut(NaiveDate, usize, usize),
) -> Result<Summary> {
    let from = from.max(seg.first_day());
    if to < from {
        return err("the end date is before the start date");
    }
    let days: Vec<NaiveDate> = std::iter::successors(Some(from), |d| Some(*d + Duration::days(1)))
        .take_while(|d| *d <= to)
        .filter(|d| !matches!(d.weekday(), Weekday::Sat | Weekday::Sun))
        .collect();
    let mut dl = Downloader::new()?;
    let mut sum = Summary {
        days: days.len(),
        ..Default::default()
    };
    let mut batch = Batch::default();
    for (i, &d) in days.iter().enumerate() {
        progress(d, i, days.len());
        let bytes = match dl.fetch(seg, d) {
            Ok(Some(b)) => b,
            Ok(None) => continue,
            Err(e) => {
                sum.errors.push((d.to_string(), e.0));
                continue;
            }
        };
        let rows = match parse_file(&bytes) {
            Ok((_, rows)) => rows,
            Err(e) => {
                sum.errors.push((d.to_string(), e.0));
                continue;
            }
        };
        sum.files += 1;
        add_rows(&mut batch, &rows);
    }
    let (series, bars) = batch.write(store, seg.source(), "1d", &meta())?;
    sum.series = series;
    sum.bars = bars;
    Ok(sum)
}

/// Import bhavcopy files the user already has (zip or CSV).
pub fn import_files(store: &dyn BarStore, files: &[Vec<u8>]) -> Result<Summary> {
    let mut by_seg: [Batch; 2] = Default::default();
    let mut sum = Summary::default();
    for f in files {
        let (seg, rows) = parse_file(f)?;
        sum.files += 1;
        add_rows(&mut by_seg[(seg == Segment::Futures) as usize], &rows);
    }
    for (i, b) in by_seg.into_iter().enumerate() {
        let seg = if i == 0 {
            Segment::Equities
        } else {
            Segment::Futures
        };
        let (s, n) = b.write(store, seg.source(), "1d", &meta())?;
        sum.series += s;
        sum.bars += n;
    }
    Ok(sum)
}

fn add_rows(batch: &mut Batch, rows: &[Row]) {
    for r in rows {
        // Untraded rows carry zero prices.
        if r.open <= 0.0 || r.high <= 0.0 || r.low <= 0.0 || r.close <= 0.0 {
            continue;
        }
        batch.push(
            &r.instrument,
            day_time(r.date),
            [r.open, r.high, r.low, r.close, r.volume],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn urls() {
        assert_eq!(
            url(Segment::Equities, d(2004, 6, 1), Format::Old),
            format!("{BASE}/content/historical/EQUITIES/2004/JUN/cm01JUN2004bhav.csv.zip")
        );
        assert_eq!(
            url(Segment::Futures, d(2026, 12, 17), Format::Udiff),
            format!("{BASE}/content/fo/BhavCopy_NSE_FO_0_0_0_20261217_F_0000.csv.zip")
        );
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("13-JUL-20"), Some(d(2020, 7, 13)));
        assert_eq!(parse_date("1-Jun-2004"), Some(d(2004, 6, 1)));
        assert_eq!(parse_date("2026-12-17"), Some(d(2026, 12, 17)));
        assert_eq!(parse_date("junk"), None);
    }

    #[test]
    fn old_equities() {
        let csv =
            b"SYMBOL,SERIES,OPEN,HIGH,LOW,CLOSE,LAST,PREVCLOSE,TOTTRDQTY,TOTTRDVAL,TIMESTAMP,\n\
RELIANCE,EQ,435,443,432.15,434.2,432.55,429.8,6215267,2725093768.45,1-JUN-2004,\n\
GOI2033,GS,100,100,100,100,100,100,5,500,1-JUN-2004,\n";
        let (seg, rows) = parse_file(csv).unwrap();
        assert_eq!(seg, Segment::Equities);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].instrument, "RELIANCE");
        assert_eq!(rows[0].date, d(2004, 6, 1));
        assert_eq!((rows[0].close, rows[0].volume), (434.2, 6215267.0));
    }

    const UDIFF_HEAD: &str = "TradDt,BizDt,Sgmt,Src,FinInstrmTp,FinInstrmId,ISIN,TckrSymb,SctySrs,XpryDt,FininstrmActlXpryDt,StrkPric,OptnTp,FinInstrmNm,OpnPric,HghPric,LwPric,ClsPric,LastPric,PrvsClsgPric,UndrlygPric,SttlmPric,OpnIntrst,ChngInOpnIntrst,TtlTradgVol,TtlTrfVal,TtlNbOfTxsExctd,SsnId,NewBrdLotQty,Rmks,Rsvd1,Rsvd2,Rsvd3,Rsvd4\n";

    #[test]
    fn udiff_equities() {
        let csv = format!(
            "{UDIFF_HEAD}2026-12-17,2026-12-17,CM,NSE,STK,2885,INE002A01018,RELIANCE,EQ,,,,,RELIANCE INDUSTRIES LTD,1250.0,1262.5,1245.1,1258.3,1258.0,1249.9,,1258.3,,,8123456,1.02E10,120000,F1,1,,,,,\n"
        );
        let (seg, rows) = parse_file(csv.as_bytes()).unwrap();
        assert_eq!(seg, Segment::Equities);
        assert_eq!(rows[0].instrument, "RELIANCE");
        assert_eq!(
            (rows[0].open, rows[0].close, rows[0].volume),
            (1250.0, 1258.3, 8123456.0)
        );
    }

    #[test]
    fn udiff_futures_skip_options() {
        let csv = format!(
            "{UDIFF_HEAD}2026-12-17,2026-12-17,FO,NSE,IDF,35001,,NIFTY,,2026-12-29,2026-12-29,,,NIFTY26DECFUT,25800,25910,25750,25880,25880,25790,25850,25880,1.2E7,1000,150000,2.9E11,40000,F1,75,,,,,\n\
2026-12-17,2026-12-17,FO,NSE,IDO,35002,,NIFTY,,2026-12-29,2026-12-29,26000,CE,NIFTY26DEC26000CE,90,120,80,100,100,95,25850,100,1E6,10,5000,1E7,800,F1,75,,,,,\n"
        );
        let (seg, rows) = parse_file(csv.as_bytes()).unwrap();
        assert_eq!(seg, Segment::Futures);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].instrument, "NIFTY26DECFUT");
        assert_eq!((rows[0].close, rows[0].volume), (25880.0, 150000.0));
    }

    #[test]
    fn old_futures() {
        let csv = b"INSTRUMENT,SYMBOL,EXPIRY_DT,STRIKE_PR,OPTION_TYP,OPEN,HIGH,LOW,CLOSE,SETTLE_PR,CONTRACTS,VAL_INLAKH,OPEN_INT,CHG_IN_OI,TIMESTAMP,\n\
FUTIDX,NIFTY,25-Jun-2009,0,XX,4300,4350,4280,4330,4330,250000,540000,30000000,100000,01-JUN-2009,\n\
OPTIDX,NIFTY,25-Jun-2009,4500,CE,50,60,40,55,55,1000,100,20000,100,01-JUN-2009,\n";
        let (seg, rows) = parse_file(csv).unwrap();
        assert_eq!(seg, Segment::Futures);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].instrument, "NIFTY09JUNFUT");
        assert_eq!(rows[0].date, d(2009, 6, 1));
    }

    #[test]
    fn imports_files_into_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = speedycharts_store::ParquetBarStore::new(dir.path());
        let day1 =
            b"SYMBOL,SERIES,OPEN,HIGH,LOW,CLOSE,LAST,PREVCLOSE,TOTTRDQTY,TOTTRDVAL,TIMESTAMP,\n\
RELIANCE,EQ,435,443,432.15,434.2,432.55,429.8,6215267,1,01-JUN-2004,\n\
IDLE,EQ,0,0,0,0,0,10,0,0,01-JUN-2004,\n"
                .to_vec();
        let day2 =
            b"SYMBOL,SERIES,OPEN,HIGH,LOW,CLOSE,LAST,PREVCLOSE,TOTTRDQTY,TOTTRDVAL,TIMESTAMP,\n\
RELIANCE,EQ,434,440,430,438,438,434.2,5000000,1,02-JUN-2004,\n"
                .to_vec();
        // Out of order on purpose.
        let s = import_files(&store, &[day2, day1]).unwrap();
        assert_eq!((s.files, s.series, s.bars), (2, 1, 2));
        let key = speedycharts_store::SeriesKey::new("nse", "RELIANCE", "1d");
        let b = store.read(&key, None, None).unwrap();
        assert_eq!(b.close, vec![434.2, 438.0]);
        assert_eq!(b.time[0], day_time(d(2004, 6, 1)));
        assert_eq!(store.meta(&key).unwrap().exchange, "NSE");
    }
}
