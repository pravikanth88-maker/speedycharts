//! wasm-bindgen surface of `speedycharts-plot`: JSON in, JSON out.
#![cfg(target_arch = "wasm32")]

use wasm_bindgen::prelude::*;

fn scene(json: &str) -> Result<speedycharts_plot::Scene, String> {
    let v = serde_json::from_str(json).map_err(|e| e.to_string())?;
    speedycharts_plot::draw(&v)
}

/// Every chart type with an example, as JSON.
#[wasm_bindgen(js_name = plotTypes)]
pub fn plot_types() -> String {
    speedycharts_plot::catalog().to_string()
}

/// A description to shapes, or `{"error": …}`.
#[wasm_bindgen(js_name = plotDraw)]
pub fn plot_draw(json: &str) -> String {
    match scene(json).and_then(|s| serde_json::to_string(&s).map_err(|e| e.to_string())) {
        Ok(s) => s,
        Err(e) => serde_json::json!({ "error": e }).to_string(),
    }
}

/// A description to an SVG document.
#[wasm_bindgen(js_name = plotSvg)]
pub fn plot_svg(json: &str) -> Result<String, JsError> {
    scene(json).map(|s| s.svg()).map_err(|e| JsError::new(&e))
}
