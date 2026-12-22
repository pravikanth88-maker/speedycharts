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

#[cfg(target_arch = "wasm32")]
fn json_call<Q: serde::de::DeserializeOwned, A: serde::Serialize>(
    json: &str,
    f: impl FnOnce(&Q) -> Result<A, String>,
) -> String {
    match serde_json::from_str::<Q>(json)
        .map_err(|e| e.to_string())
        .and_then(|q| f(&q))
    {
        Ok(a) => serde_json::to_string(&a).unwrap_or_default(),
        Err(e) => serde_json::json!({ "error": e }).to_string(),
    }
}

/// Everything about a plan (`strategy::analyze_plan`): JSON in, JSON or `{"error": …}` out.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsPlan)]
pub fn options_plan(request_json: &str) -> String {
    json_call(request_json, speedycharts_options::strategy::analyze_plan)
}

/// The legs of a template (`strategy::build_template`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsTemplate)]
pub fn options_template(request_json: &str) -> String {
    json_call(request_json, speedycharts_options::strategy::build_template)
}

/// `[id, name]` of every template.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsTemplates)]
pub fn options_templates() -> String {
    let list: Vec<(&str, &str)> = speedycharts_options::strategy::TEMPLATES
        .iter()
        .map(|t| (t.0, t.1))
        .collect();
    serde_json::to_string(&list).unwrap_or_default()
}

/// IVs, Greeks, PCR, max pain and gamma exposure of a chain (`chain::analyze_chain`).
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsChain)]
pub fn options_chain(request_json: &str) -> String {
    json_call(request_json, speedycharts_options::chain::analyze_chain)
}

/// P&L of `legs` (JSON) along a path: days since entry and price at each step.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsPath)]
pub fn options_path(legs_json: &str, rate_pct: f64, days: &[f64], prices: &[f64]) -> String {
    json_call(
        legs_json,
        |legs: &Vec<speedycharts_options::strategy::PlanLeg>| {
            let path: Vec<(f64, f64)> = days.iter().copied().zip(prices.iter().copied()).collect();
            Ok(speedycharts_options::strategy::path_pnl(
                legs, rate_pct, &path,
            ))
        },
    )
}

/// `[rank, percentile]` of `now` in its history, or empty with too little history.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsIvRank)]
pub fn options_iv_rank(history: &[f64], now: f64) -> Vec<f64> {
    speedycharts_options::chain::iv_rank(history, now).map_or_else(Vec::new, |(a, b)| vec![a, b])
}

/// American option price (binomial tree). For an option on a future pass `q = r`.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = optionsAmerican)]
pub fn options_american(
    is_call: bool,
    spot: f64,
    strike: f64,
    t: f64,
    r: f64,
    q: f64,
    sigma: f64,
) -> f64 {
    let kind = if is_call {
        OptionType::Call
    } else {
        OptionType::Put
    };
    speedycharts_options::chain::american(kind, spot, strike, t, r, q, sigma, 301)
}
