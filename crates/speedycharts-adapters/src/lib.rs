//! Data sources (native only). See docs/ARCHITECTURE.md section 11.2.
//!
//! - [`nse`]: NSE bhavcopy, the exchange's daily price files, downloaded from its public
//!   archive: equities (capital market) and futures (F&O), back to 1994 and 2000.
//! - [`mcx`]: MCX bhavcopy files the user saved from mcxindia.com (the site refuses
//!   scripted downloads).
//! - [`kite`]: Zerodha Kite Connect: the user's own API key, the broker's daily login,
//!   instruments and historical candles.
//! - [`ticker`]: Kite's live quotes over its WebSocket (market data only).
//! - [`custom`]: any HTTP API that returns candles, described by the user.
//! - [`secrets`]: API keys and access tokens live in the OS keychain only.
//!
//! Each importer writes daily or intraday bars into the local store
//! ([`speedycharts_store::BarStore`]).

pub mod custom;
pub mod kite;
pub mod login;
pub mod mcx;
pub mod nse;
pub mod record;
pub mod secrets;
pub mod ticker;

use speedycharts_model::Bars;
use speedycharts_store::{BarStore, SeriesKey, SeriesMeta};
use std::collections::BTreeMap;

/// An adapter error, with enough context to show to a user.
#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

macro_rules! from_error {
    ($($t:ty),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error(e.to_string())
            }
        }
    )*};
}
from_error!(
    std::io::Error,
    csv::Error,
    serde_json::Error,
    reqwest::Error,
    zip::result::ZipError,
    keyring::Error,
    speedycharts_store::StoreError
);

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error(msg.into()))
}

/// India Standard Time, seconds east of UTC.
pub const IST: i64 = 19_800;

/// Sent with every request: who is asking, honestly. No link in it: NSE's archive
/// stalls requests whose user agent carries a URL.
pub const USER_AGENT: &str = concat!("SpeedyCharts/", env!("CARGO_PKG_VERSION"));

/// Daily bars are stamped at 00:00 UTC of the trading date (as the other importers do).
pub(crate) fn day_time(d: chrono::NaiveDate) -> i64 {
    d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp()
}

/// Bars gathered per instrument before they are written, so each series is written once.
#[derive(Default)]
pub struct Batch {
    pub series: BTreeMap<String, Bars>,
}

impl Batch {
    /// Add a bar: time, then open, high, low, close, volume.
    pub fn push(&mut self, instrument: &str, t: i64, [o, h, l, c, v]: [f64; 5]) {
        self.series
            .entry(instrument.to_string())
            .or_default()
            .push(t, o, h, l, c, v);
    }

    /// Write every series (sorted by time, one bar per time) as `source/<instrument>/tf`.
    /// Returns the number of series and bars written.
    pub fn write(
        self,
        store: &dyn BarStore,
        source: &str,
        timeframe: &str,
        meta: &SeriesMeta,
    ) -> Result<(usize, usize)> {
        let (mut series, mut bars) = (0, 0);
        for (instrument, b) in self.series {
            let b = sorted_unique(b);
            bars += b.len();
            series += 1;
            store.write(&SeriesKey::new(source, &instrument, timeframe), meta, &b)?;
        }
        Ok((series, bars))
    }
}

/// Bars in time order, keeping the last bar seen for a repeated time.
pub(crate) fn sorted_unique(b: Bars) -> Bars {
    let mut idx: Vec<usize> = (0..b.len()).collect();
    idx.sort_by_key(|&i| (b.time[i], std::cmp::Reverse(i)));
    let mut out = Bars::default();
    let mut last = None;
    for i in idx {
        if last == Some(b.time[i]) {
            continue;
        }
        last = Some(b.time[i]);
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

/// "NIFTY", 2026-12-31 → "NIFTY26DECFUT": the futures name Kite and most Indian
/// platforms use, so one contract has one name across sources.
pub fn futures_name(symbol: &str, expiry: chrono::NaiveDate) -> String {
    format!(
        "{symbol}{}FUT",
        expiry.format("%y%b").to_string().to_uppercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_sorts_and_dedups() {
        let mut b = Batch::default();
        b.push("A", 20, [1.0; 5]);
        b.push("A", 10, [2.0; 5]);
        b.push("A", 20, [3.0; 5]);
        let a = sorted_unique(b.series.remove("A").unwrap());
        assert_eq!(a.time, vec![10, 20]);
        assert_eq!(a.close, vec![2.0, 3.0]);
    }

    #[test]
    fn names_futures_like_kite() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        assert_eq!(futures_name("NIFTY", d), "NIFTY26DECFUT");
    }
}
