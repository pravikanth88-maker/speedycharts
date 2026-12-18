//! Time and price math, scales and series storage. No GPU or I/O dependencies.
//! See docs/ARCHITECTURE.md section 5.
//!
//! M1 (first cut): a flat bar series, the camera that maps bar index and price to
//! pixels, axis tick generation, calendar dates and number formatting. Chunking and
//! the LOD pyramid (5.3, 5.4) come next.

pub mod bars;
pub mod format;
pub mod scale;
pub mod synthetic;
pub mod time;

pub use bars::Bars;
pub use scale::{PriceScale, TimeScale};
