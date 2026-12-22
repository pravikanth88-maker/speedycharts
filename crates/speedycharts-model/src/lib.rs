//! Time and price math, scales and series storage. No GPU or I/O dependencies.
//! See docs/ARCHITECTURE.md section 5.
//!
//! A bar series and its level-of-detail pyramid, the camera that maps bar index and
//! price to pixels, axis tick generation, calendar dates and number formatting.

pub mod bars;
pub mod flow;
pub mod format;
pub mod lod;
pub mod profile;
pub mod scale;
pub mod synthetic;
pub mod time;

pub use bars::Bars;
pub use lod::{Level, Pyramid};
pub use scale::{PriceScale, PriceTick, ScaleMode, TimeScale};
