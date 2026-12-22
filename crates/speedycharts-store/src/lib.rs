//! Local store (native only). See docs/ARCHITECTURE.md section 11.3.
//!
//! - **Bars** ([`BarStore`], [`ParquetBarStore`]): Parquet files partitioned by
//!   `source/instrument/timeframe/year.parquet`, readable by any Parquet tool (DuckDB,
//!   pandas, Polars). Writes merge by time and replace a year file atomically.
//! - **App state** ([`AppStore`], [`SqliteAppStore`]): instruments and JSON documents
//!   (layouts, watchlists, drawings, indicator sets, settings) in one SQLite file.
//! - **Recordings** ([`flow`]): trades and order-book snapshots for the order-flow charts.
//! - **Import** ([`import`]): CSV, Parquet and SpeedyCharts JSON bar files.
//!
//! Both stores are embedded: nothing to install or run.

pub mod app;
pub mod bars;
pub mod flow;
pub mod import;

pub use app::{AppStore, Instrument, SqliteAppStore};
pub use bars::{BarStore, ParquetBarStore, SeriesKey, SeriesMeta, SeriesSummary, parquet_bytes};

/// The bar columns type, re-exported so users of the store need not depend on the
/// model crate.
pub use speedycharts_model as bars_model;

use std::path::PathBuf;

/// A store error, with enough context to show to a user.
#[derive(Debug)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

pub type Result<T> = std::result::Result<T, StoreError>;

macro_rules! from_error {
    ($($t:ty),*) => {$(
        impl From<$t> for StoreError {
            fn from(e: $t) -> Self {
                StoreError(e.to_string())
            }
        }
    )*};
}
from_error!(
    std::io::Error,
    parquet::errors::ParquetError,
    arrow_schema::ArrowError,
    rusqlite::Error,
    csv::Error,
    serde_json::Error
);

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(StoreError(msg.into()))
}

/// Where the store lives: `SPEEDYCHARTS_STORE` if set; else `<repo>/data/store` in a
/// development build (git-ignored); else the user's data folder.
pub fn default_root() -> PathBuf {
    if let Some(p) = std::env::var_os("SPEEDYCHARTS_STORE") {
        return PathBuf::from(p);
    }
    if cfg!(debug_assertions) {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/store");
    }
    if cfg!(target_os = "macos")
        && let Some(h) = std::env::var_os("HOME")
    {
        return PathBuf::from(h).join("Library/Application Support/SpeedyCharts/store");
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("SpeedyCharts").join("store")
}
