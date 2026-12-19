//! Feed core: normalised ticks, tick → bar aggregation for 1s … 1M with exchange
//! session rules, and the rules that decide whether data may be shown as live.
//! See docs/ARCHITECTURE.md section 11.
//!
//! This part has no I/O and no async runtime, so the same code runs in the native
//! feed hub and inside the WASM engine (the web build streams in its worker). Source
//! adapters, which do the I/O, sit on top of it.

pub mod builder;
pub mod interval;
pub mod series;
pub mod state;

pub use builder::{BarBuilder, Updates};
pub use interval::{Interval, Session};
pub use series::{Gap, gaps, resample};
pub use state::{DataState, FeedKind, FeedStatus};

/// One trade, normalised. `time_ms` is milliseconds since the Unix epoch (UTC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub time_ms: i64,
    pub price: f64,
    pub size: f64,
}

/// One OHLCV bar. `time` is the bar's start, seconds since the Unix epoch (UTC).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Bar {
    /// A bar that opens with this trade.
    pub fn open_with(time: i64, t: &Tick) -> Self {
        Self {
            time,
            open: t.price,
            high: t.price,
            low: t.price,
            close: t.price,
            volume: t.size,
        }
    }

    /// A bar with no trades, flat at `price`.
    pub fn flat(time: i64, price: f64) -> Self {
        Self {
            time,
            open: price,
            high: price,
            low: price,
            close: price,
            volume: 0.0,
        }
    }
}
