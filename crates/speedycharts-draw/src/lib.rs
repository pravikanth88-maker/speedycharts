//! Drawing tools for SpeedyCharts.
//!
//! Drawings are anchored in (UTC time, price), never in bar index, so they keep
//! their place on every timeframe and through data backfills. This crate holds the
//! document model ([`model`]), the time ↔ bar-index mapping with projected future
//! bars ([`time`]), each tool's geometry ([`geometry`]), the R-tree hit index
//! ([`index`]) and the editor ([`editor`]). It knows nothing of the GPU: the engine
//! turns a [`Scene`] into draw calls.

pub mod editor;
pub mod geometry;
pub mod index;
pub mod model;
pub mod time;

pub use editor::{Editor, Hit, Magnet, Part, Snap, Tool};
pub use geometry::{Align, Scene, Seg, Text, View};
pub use model::{Anchor, Document, Drawing, Kind, Layer, rgba};
pub use time::TimeAxis;
