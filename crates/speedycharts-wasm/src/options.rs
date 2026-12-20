//! wasm-bindgen helpers exposing `speedycharts-options` (Black-76 pricing, Greeks, IV, the payoff view).

#[cfg(target_arch = "wasm32")]
use speedycharts_options::{OptionType, black76, implied_vol_black76};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsBlack76)]
pub fn options_black76(
    is_call: bool,
    forward: f64,
    strike: f64,
    t: f64,
    r: f64,
    sigma: f64,
) -> String {
    let kind = if is_call {
        OptionType::Call
    } else {
        OptionType::Put
    };
    let g = black76(kind, forward, strike, t, r, sigma);
    serde_json::to_string(&g).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsImpliedVol)]
pub fn options_implied_vol(
    is_call: bool,
    forward: f64,
    strike: f64,
    t: f64,
    r: f64,
    market_price: f64,
) -> f64 {
    let kind = if is_call {
        OptionType::Call
    } else {
        OptionType::Put
    };
    implied_vol_black76(kind, forward, strike, t, r, market_price).unwrap_or(f64::NAN)
}

/// The payoff view's whole model (`speedycharts_options::analysis`): request
/// JSON in, analysis JSON out, or `{"error": …}`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsAnalyze)]
pub fn options_analyze(request_json: &str) -> String {
    let out = serde_json::from_str::<speedycharts_options::Request>(request_json)
        .map_err(|e| e.to_string())
        .and_then(|q| speedycharts_options::analyze(&q));
    match out {
        Ok(a) => serde_json::to_string(&a).unwrap_or_default(),
        Err(e) => serde_json::json!({ "error": e }).to_string(),
    }
}

/// A strike interval suited to a price (50 for 24,000; 2.5 for 1,250).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsStrikeStep)]
pub fn options_strike_step(price: f64) -> f64 {
    speedycharts_options::analysis::strike_step(price)
}

/// A leg width suited to a price (500 for 24,000; 25 for 1,250).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsDefaultWidth)]
pub fn options_default_width(price: f64) -> f64 {
    speedycharts_options::analysis::default_width(price)
}
