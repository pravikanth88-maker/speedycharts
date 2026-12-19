//! MCX bhavcopy: the daily price file from mcxindia.com (Market Data → Bhavcopy →
//! download as CSV). The site refuses scripted downloads, so the user saves the files
//! and imports them here.
//!
//! Columns are found by name, since the site has renamed them over the years ("Date",
//! "Instrument Name", "Symbol", "Expiry Date", "Option Type", "Open", "High", "Low",
//! "Close", "Volume(Lots)", ...). Futures become one daily series per contract (source
//! `mcx`, named like `CRUDEOIL26JANFUT`); options are skipped.

use crate::{Batch, Error, IST, Result, day_time, err, futures_name};
use chrono::NaiveDate;
use speedycharts_store::{BarStore, SeriesMeta};

/// Dates as MCX has written them: `18 Dec 2026`, `18-Dec-2026`, `18DEC2026`,
/// `18/12/2026`, `2026-12-18`, `12/18/2026` is not accepted (day first only).
pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim().trim_matches('"');
    for f in [
        "%d %b %Y", "%d-%b-%Y", "%d%b%Y", "%d/%m/%Y", "%Y-%m-%d", "%d-%m-%Y",
    ] {
        // chrono's %b wants "Dec": normalise the case of letters.
        let norm: String = {
            let mut out = String::new();
            let mut prev_alpha = false;
            for c in s.chars() {
                if c.is_ascii_alphabetic() {
                    out.push(if prev_alpha {
                        c.to_ascii_lowercase()
                    } else {
                        c.to_ascii_uppercase()
                    });
                    prev_alpha = true;
                } else {
                    out.push(c);
                    prev_alpha = false;
                }
            }
            out
        };
        if let Ok(d) = NaiveDate::parse_from_str(&norm, f) {
            return Some(d);
        }
    }
    None
}

fn norm(h: &str) -> String {
    h.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn num(s: &str) -> f64 {
    s.trim().replace(',', "").parse::<f64>().unwrap_or(0.0)
}

/// One futures bar from a bhavcopy.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub date: NaiveDate,
    pub instrument: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    /// Lots traded.
    pub volume: f64,
}

/// Parse an MCX bhavcopy CSV; futures rows only.
pub fn parse(csv: &[u8]) -> Result<Vec<Row>> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(csv);
    let headers: Vec<String> = rdr.headers()?.iter().map(norm).collect();
    // The first column whose normalised name starts with any of the prefixes.
    let find = |prefixes: &[&str]| {
        prefixes
            .iter()
            .find_map(|p| headers.iter().position(|h| h.starts_with(p)))
    };
    let need = |prefixes: &[&str], what: &str| {
        find(prefixes).ok_or_else(|| {
            Error(format!(
                "not an MCX bhavcopy: no {what} column (columns: {headers:?})"
            ))
        })
    };
    let date = need(&["date", "tradedate", "tradingdate"], "date")?;
    let kind = need(&["instrumentname", "instrument"], "instrument")?;
    let symbol = need(&["symbol", "commodity"], "symbol")?;
    let expiry = need(&["expirydate", "expiry"], "expiry")?;
    let option = find(&["optiontype", "optiontyp"]);
    let open = need(&["open"], "open")?;
    let high = need(&["high"], "high")?;
    let low = need(&["low"], "low")?;
    let close = need(&["close"], "close")?;
    let volume = find(&["volumelots", "volume", "tradedquantity"]);

    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let get = |i: usize| rec.get(i).unwrap_or("").trim();
        let k = get(kind).to_ascii_uppercase();
        let opt = option.map(get).unwrap_or("").to_ascii_uppercase();
        let is_option = k.starts_with("OPT") || matches!(opt.as_str(), "CE" | "PE");
        if !k.starts_with("FUT") || is_option || get(symbol).is_empty() {
            continue;
        }
        let (Some(d), Some(x)) = (parse_date(get(date)), parse_date(get(expiry))) else {
            return err(format!("bad date in the row for {}", get(symbol)));
        };
        out.push(Row {
            date: d,
            instrument: futures_name(&get(symbol).to_ascii_uppercase(), x),
            open: num(get(open)),
            high: num(get(high)),
            low: num(get(low)),
            close: num(get(close)),
            volume: volume.map_or(0.0, |i| num(get(i)).max(0.0)),
        });
    }
    Ok(out)
}

pub fn meta() -> SeriesMeta {
    SeriesMeta {
        exchange: "MCX".into(),
        utc_offset_secs: IST,
    }
}

/// Import saved bhavcopy files. Returns (files, series, bars).
pub fn import_files(store: &dyn BarStore, files: &[Vec<u8>]) -> Result<(usize, usize, usize)> {
    let mut batch = Batch::default();
    for f in files {
        let csv = if f.starts_with(b"PK") {
            crate::nse::unzip_csv(f)?
        } else {
            f.clone()
        };
        for r in parse(&csv)? {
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
    let (series, bars) = batch.write(store, "mcx", "1d", &meta())?;
    Ok((files.len(), series, bars))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 18);
        for s in [
            "18 Dec 2026",
            "18-DEC-2026",
            "18DEC2026",
            "18/12/2026",
            "2026-12-18",
        ] {
            assert_eq!(parse_date(s), d, "{s}");
        }
    }

    #[test]
    fn futures_only() {
        let csv = b"Date,Instrument Name,Symbol,Expiry Date,Option Type,Strike Price,Open,High,Low,Close,Previous Close,Volume(Lots),Volume(In 000's),Value(In Lakhs),Open Interest(Lots)\n\
18 Dec 2026,FUTCOM,CRUDEOIL,19JAN2027,-,0,5800,5850,5760,5832,5790,\"12,345\",123,7000,9000\n\
18 Dec 2026,OPTFUT,CRUDEOIL,15JAN2027,CE,6000,40,55,35,50,42,800,8,40,1200\n\
18 Dec 2026,FUTCOM,GOLD,05FEB2027,-,0,76000,76500,75800,76300,76100,5000,5,3000,12000\n";
        let rows = parse(csv).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].instrument, "CRUDEOIL27JANFUT");
        assert_eq!((rows[0].close, rows[0].volume), (5832.0, 12345.0));
        assert_eq!(rows[1].instrument, "GOLD27FEBFUT");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"a,b,c\n1,2,3\n").is_err());
    }
}
