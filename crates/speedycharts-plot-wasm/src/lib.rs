//! wasm-bindgen surface of `speedycharts-plot`: JSON in, JSON out.
#![cfg(target_arch = "wasm32")]

use speedycharts_model::Bars;
use speedycharts_ta::formula::{self, Other};
use std::collections::HashMap;
use std::sync::Arc;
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

/// Register a GeoJSON FeatureCollection or TopoJSON Topology under `name` for reuse via `geoRef`.
#[wasm_bindgen(js_name = registerGeo)]
pub fn register_geo(name: &str, json: &str) -> Result<(), JsError> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| JsError::new(&e.to_string()))?;
    speedycharts_plot::register_geo(name, v);
    Ok(())
}

/// Remove a previously registered map geometry.
#[wasm_bindgen(js_name = unregisterGeo)]
pub fn unregister_geo(name: &str) -> bool {
    speedycharts_plot::unregister_geo(name)
}

/// List registered map geometry names as JSON array.
#[wasm_bindgen(js_name = listGeo)]
pub fn list_geo() -> String {
    serde_json::json!(speedycharts_plot::list_geo()).to_string()
}

/// What a formula is, as JSON: the symbols it reads, a name per line it draws and whether
/// it lies on the price; or `{"error": …, "at": character}`.
#[wasm_bindgen(js_name = checkFormula)]
pub fn check_formula(text: &str) -> String {
    match formula::compile(text, &[], &|_| None) {
        Ok(p) => {
            serde_json::json!({ "symbols": p.symbols, "names": p.names, "onPrice": p.on_price })
        }
        Err(e) => serde_json::json!({ "error": e.message, "at": e.at }),
    }
    .to_string()
}

/// The functions formulas may call, as JSON: `[name, arguments, meaning]`.
#[wasm_bindgen(js_name = formulaFunctions)]
pub fn formula_functions() -> String {
    serde_json::json!(formula::FUNCTIONS).to_string()
}

/// Bars of several symbols, to work out new ones from.
#[wasm_bindgen]
#[derive(Default)]
pub struct SymbolBook(HashMap<String, Arc<Other>>);

#[wasm_bindgen]
impl SymbolBook {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(clippy::too_many_arguments)]
    /// A symbol's bars, or (`tail`) only its newer ones.
    pub fn set(
        &mut self,
        name: String,
        tail: bool,
        time: Vec<f64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<(), JsError> {
        let time = time.into_iter().map(|t| t as i64).collect();
        let bars = Bars::new(time, open, high, low, close, volume)
            .map_err(|e| JsError::new(&e.to_string()))?;
        let o = self.0.entry(name).or_default();
        if tail {
            o.update(&bars);
        } else {
            o.set(bars);
        }
        Ok(())
    }

    /// The formula's bars: times, opens, highs, lows and closes, one after another.
    pub fn combine(&self, text: &str) -> Result<Vec<f64>, JsError> {
        let b = formula::combine(text, &|s| self.0.get(s).cloned())
            .map_err(|e| JsError::new(&e.message))?;
        let times = b.time.iter().map(|&t| t as f64);
        let rest = [&b.open, &b.high, &b.low, &b.close];
        Ok(times.chain(rest.into_iter().flatten().copied()).collect())
    }
}
