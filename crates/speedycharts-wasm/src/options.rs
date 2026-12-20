//! wasm-bindgen helpers exposing `speedycharts-options` (Black-76 pricing, Greeks, IV, plans).

#[cfg(target_arch = "wasm32")]
use speedycharts_options::{OptionType, Plan, black76, implied_vol_black76};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsBlack76)]
pub fn options_black76(is_call: bool, forward: f64, strike: f64, t: f64, r: f64, sigma: f64) -> String {
    let kind = if is_call { OptionType::Call } else { OptionType::Put };
    let g = black76(kind, forward, strike, t, r, sigma);
    serde_json::to_string(&g).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsImpliedVol)]
pub fn options_implied_vol(is_call: bool, forward: f64, strike: f64, t: f64, r: f64, market_price: f64) -> f64 {
    let kind = if is_call { OptionType::Call } else { OptionType::Put };
    implied_vol_black76(kind, forward, strike, t, r, market_price).unwrap_or(f64::NAN)
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsPlanValue)]
pub fn options_plan_value(plan_json: &str, forward: f64, t: f64, r: f64, iv_shift: f64) -> String {
    let Ok(plan) = serde_json::from_str::<Plan>(plan_json) else {
        return String::new();
    };
    let g = plan.value_black76(forward, t, r, iv_shift);
    serde_json::to_string(&g).unwrap_or_default()
}
