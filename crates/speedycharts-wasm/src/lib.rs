//! wasm-bindgen surface of the SpeedyCharts engine.
//!
//! The same WASM module runs in two hosts:
//! - **WorkerHost** (default): a Web Worker owning an `OffscreenCanvas`.
//! - **MainThreadHost** (fallback): the page's main thread owning an `HtmlCanvasElement`.
//!
//! The host (TypeScript in `packages/chart`) owns the frame loop and input; this
//! module only creates the engine and runs frames. See docs/ARCHITECTURE.md section 3.

#[cfg(any(target_arch = "wasm32", test))]
mod plot_bridge;
#[cfg(target_arch = "wasm32")]
mod web;

pub mod catalog;
pub mod options;
