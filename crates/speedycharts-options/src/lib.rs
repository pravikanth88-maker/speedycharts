//! Option pricing (Black-76 and Black-Scholes-Merton), implied volatility solver,
//! analytic Greeks, and multi-leg strategy payoff/valuation.
//!
//! Pure math, zero GPU/I/O dependencies so it runs identically in native Rust and WASM.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use serde::{Deserialize, Serialize};

pub mod templates;
pub use templates::{Market, PayoffStats};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionType {
    Call,
    Put,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Greeks {
    pub price: f64,
    pub delta: f64,
    pub gamma: f64,
    /// Per 1.00 (100 percentage points) change in volatility.
    pub vega: f64,
    /// Per calendar year (divide by 365.0 for per-day decay).
    pub theta: f64,
    /// Per 1.00 change in interest rate.
    pub rho: f64,
}

/// Standard normal PDF.
#[inline]
pub fn norm_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * PI).sqrt()
}

/// Standard normal CDF (Abramowitz & Stegun 7.1.26, max error < 1.5e-7; erfc refinement for tails).
#[inline]
pub fn norm_cdf(x: f64) -> f64 {
    0.5 * erfc(-x * FRAC_1_SQRT_2)
}

/// Complementary error function (Numerical Recipes `erfcc`, accuracy ~1.2e-7).
fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = t
        * (-z * z - 1.26551223
            + t * (1.00002368
                + t * (0.37409196
                    + t * (0.09678418
                        + t * (-0.18628806
                            + t * (0.27886807
                                + t * (-1.13520398
                                    + t * (1.48851587
                                        + t * (-0.82215223 + t * 0.17087277)))))))))
            .exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// Intrinsic payoff of a single option at expiry.
#[inline]
pub fn intrinsic(kind: OptionType, spot: f64, strike: f64) -> f64 {
    match kind {
        OptionType::Call => (spot - strike).max(0.0),
        OptionType::Put => (strike - spot).max(0.0),
    }
}

/// Black-76 futures/forward option pricing and analytic Greeks.
///
/// `t`: time to expiry in years, `r`: continuously compounded risk-free rate,
/// `sigma`: annualized volatility.
pub fn black76(kind: OptionType, forward: f64, strike: f64, t: f64, r: f64, sigma: f64) -> Greeks {
    if t <= 0.0 || sigma <= 0.0 || forward <= 0.0 || strike <= 0.0 {
        let df = (-r * t.max(0.0)).exp();
        let price = df * intrinsic(kind, forward, strike);
        let delta = match kind {
            OptionType::Call if forward > strike => df,
            OptionType::Put if forward < strike => -df,
            _ => 0.0,
        };
        return Greeks { price, delta, gamma: 0.0, vega: 0.0, theta: 0.0, rho: 0.0 };
    }
    let sqrt_t = t.sqrt();
    let v = sigma * sqrt_t;
    let d1 = ((forward / strike).ln() + 0.5 * v * v) / v;
    let d2 = d1 - v;
    let df = (-r * t).exp();
    let nd1 = norm_cdf(d1);
    let nd2 = norm_cdf(d2);
    let nmd1 = norm_cdf(-d1);
    let nmd2 = norm_cdf(-d2);
    let pdf = norm_pdf(d1);

    let (price, delta) = match kind {
        OptionType::Call => (df * (forward * nd1 - strike * nd2), df * nd1),
        OptionType::Put => (df * (strike * nmd2 - forward * nmd1), -df * nmd1),
    };
    let gamma = df * pdf / (forward * v);
    let vega = df * forward * pdf * sqrt_t;
    let theta = -df * forward * pdf * sigma / (2.0 * sqrt_t) + r * price;
    let rho = -t * price;
    Greeks { price, delta, gamma, vega, theta, rho }
}

/// Black-Scholes-Merton spot option pricing and analytic Greeks (with continuous yield `q`).
pub fn bsm(kind: OptionType, spot: f64, strike: f64, t: f64, r: f64, q: f64, sigma: f64) -> Greeks {
    if t <= 0.0 || sigma <= 0.0 || spot <= 0.0 || strike <= 0.0 {
        let price = intrinsic(kind, spot, strike);
        let delta = match kind {
            OptionType::Call if spot > strike => 1.0,
            OptionType::Put if spot < strike => -1.0,
            _ => 0.0,
        };
        return Greeks { price, delta, gamma: 0.0, vega: 0.0, theta: 0.0, rho: 0.0 };
    }
    let sqrt_t = t.sqrt();
    let v = sigma * sqrt_t;
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / v;
    let d2 = d1 - v;
    let eq = (-q * t).exp();
    let er = (-r * t).exp();
    let nd1 = norm_cdf(d1);
    let nd2 = norm_cdf(d2);
    let nmd1 = norm_cdf(-d1);
    let nmd2 = norm_cdf(-d2);
    let pdf = norm_pdf(d1);

    let (price, delta, theta, rho) = match kind {
        OptionType::Call => (
            spot * eq * nd1 - strike * er * nd2,
            eq * nd1,
            -spot * eq * pdf * sigma / (2.0 * sqrt_t) - r * strike * er * nd2 + q * spot * eq * nd1,
            strike * t * er * nd2,
        ),
        OptionType::Put => (
            strike * er * nmd2 - spot * eq * nmd1,
            -eq * nmd1,
            -spot * eq * pdf * sigma / (2.0 * sqrt_t) + r * strike * er * nmd2 - q * spot * eq * nmd1,
            -strike * t * er * nmd2,
        ),
    };
    let gamma = eq * pdf / (spot * v);
    let vega = spot * eq * pdf * sqrt_t;
    Greeks { price, delta, gamma, vega, theta, rho }
}

/// Implied volatility solver for Black-76 using Newton-Raphson with bisection fallback.
pub fn implied_vol_black76(
    kind: OptionType,
    forward: f64,
    strike: f64,
    t: f64,
    r: f64,
    market_price: f64,
) -> Option<f64> {
    if t <= 0.0 || forward <= 0.0 || strike <= 0.0 || market_price <= 0.0 {
        return None;
    }
    let min_price = (-r * t).exp() * intrinsic(kind, forward, strike);
    if market_price < min_price - 1e-10 {
        return None;
    }
    let mut sigma = 0.25;
    for _ in 0..32 {
        let g = black76(kind, forward, strike, t, r, sigma);
        let diff = g.price - market_price;
        if diff.abs() < 1e-10 {
            return Some(sigma);
        }
        if g.vega < 1e-12 {
            break;
        }
        let next = (sigma - diff / g.vega).clamp(1e-5, 5.0);
        if (next - sigma).abs() < 1e-12 {
            return Some(next);
        }
        sigma = next;
    }
    // Bisection fallback.
    let (mut lo, mut hi) = (1e-5, 5.0);
    let f_lo = black76(kind, forward, strike, t, r, lo).price - market_price;
    let f_hi = black76(kind, forward, strike, t, r, hi).price - market_price;
    if f_lo * f_hi > 0.0 {
        return None;
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        let f_mid = black76(kind, forward, strike, t, r, mid).price - market_price;
        if f_mid.abs() < 1e-10 || (hi - lo) < 1e-12 {
            return Some(mid);
        }
        if f_mid * f_lo <= 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

/// One leg of a multi-leg options plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leg {
    pub kind: OptionType,
    pub strike: f64,
    /// Positive for long, negative for short (in contracts/units, already multiplied by lot size).
    pub qty: f64,
    pub entry_price: f64,
    pub iv: f64,
}

/// A multi-leg option strategy plan for payoff & Greek valuation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub legs: Vec<Leg>,
}

impl Plan {
    /// Total P&L at expiry for a given underlying price.
    pub fn payoff_at_expiry(&self, underlying: f64) -> f64 {
        self.legs
            .iter()
            .map(|l| l.qty * (intrinsic(l.kind, underlying, l.strike) - l.entry_price))
            .sum()
    }

    /// Net Greeks and mark-to-market P&L under Black-76 with optional uniform `iv_shift`.
    pub fn value_black76(&self, forward: f64, t: f64, r: f64, iv_shift: f64) -> Greeks {
        let mut net = Greeks { price: 0.0, delta: 0.0, gamma: 0.0, vega: 0.0, theta: 0.0, rho: 0.0 };
        for l in &self.legs {
            let g = black76(l.kind, forward, l.strike, t, r, (l.iv + iv_shift).max(1e-5));
            net.price += l.qty * (g.price - l.entry_price);
            net.delta += l.qty * g.delta;
            net.gamma += l.qty * g.gamma;
            net.vega += l.qty * g.vega;
            net.theta += l.qty * g.theta;
            net.rho += l.qty * g.rho;
        }
        net
    }

    /// Approximate expiry breakeven prices over `[lo, hi]` sampled across `steps` points.
    pub fn breakevens(&self, lo: f64, hi: f64, steps: usize) -> Vec<f64> {
        if steps < 2 || hi <= lo {
            return Vec::new();
        }
        let mut out = Vec::new();
        let dx = (hi - lo) / steps as f64;
        let mut prev_x = lo;
        let mut prev_y = self.payoff_at_expiry(lo);
        for i in 1..=steps {
            let x = lo + i as f64 * dx;
            let y = self.payoff_at_expiry(x);
            if prev_y == 0.0 {
                out.push(prev_x);
            } else if prev_y * y < 0.0 {
                let frac = -prev_y / (y - prev_y);
                out.push(prev_x + frac * dx);
            }
            prev_x = x;
            prev_y = y;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black76_put_call_parity_and_iv_roundtrip() {
        let (f, k, t, r, sig) = (24_500.0, 24_800.0, 30.0 / 365.0, 0.065, 0.16);
        let c = black76(OptionType::Call, f, k, t, r, sig);
        let p = black76(OptionType::Put, f, k, t, r, sig);
        let rhs = (-r * t).exp() * (f - k);
        assert!((c.price - p.price - rhs).abs() < 1e-8, "parity failed");

        let iv_c = implied_vol_black76(OptionType::Call, f, k, t, r, c.price).unwrap();
        let iv_p = implied_vol_black76(OptionType::Put, f, k, t, r, p.price).unwrap();
        assert!((iv_c - sig).abs() < 1e-8);
        assert!((iv_p - sig).abs() < 1e-8);
    }

    #[test]
    fn bsm_matches_finite_difference_greeks() {
        let (s, k, t, r, q, sig) = (100.0, 100.0, 0.5, 0.05, 0.02, 0.20);
        let g = bsm(OptionType::Call, s, k, t, r, q, sig);
        let ds = 1e-2;
        let up = bsm(OptionType::Call, s + ds, k, t, r, q, sig).price;
        let dn = bsm(OptionType::Call, s - ds, k, t, r, q, sig).price;
        let fd_delta = (up - dn) / (2.0 * ds);
        let fd_gamma = (up - 2.0 * g.price + dn) / (ds * ds);
        assert!((g.delta - fd_delta).abs() < 1e-4, "delta {} vs fd {}", g.delta, fd_delta);
        assert!((g.gamma - fd_gamma).abs() < 1e-3, "gamma {} vs fd {}", g.gamma, fd_gamma);

        let dv = 1e-3;
        let v_up = bsm(OptionType::Call, s, k, t, r, q, sig + dv).price;
        let v_dn = bsm(OptionType::Call, s, k, t, r, q, sig - dv).price;
        assert!((g.vega - (v_up - v_dn) / (2.0 * dv)).abs() < 1e-3);
    }

    #[test]
    fn iron_condor_payoff_and_breakevens() {
        let plan = Plan {
            legs: vec![
                Leg { kind: OptionType::Put, strike: 90.0, qty: 1.0, entry_price: 1.0, iv: 0.2 },
                Leg { kind: OptionType::Put, strike: 95.0, qty: -1.0, entry_price: 3.0, iv: 0.2 },
                Leg { kind: OptionType::Call, strike: 105.0, qty: -1.0, entry_price: 3.0, iv: 0.2 },
                Leg { kind: OptionType::Call, strike: 110.0, qty: 1.0, entry_price: 1.0, iv: 0.2 },
            ],
        };
        // Net credit = 4.0, wing width = 5.0 -> max loss = -1.0, breakevens at 91 and 109.
        assert!((plan.payoff_at_expiry(100.0) - 4.0).abs() < 1e-9);
        assert!((plan.payoff_at_expiry(85.0) - (-1.0)).abs() < 1e-9);
        assert!((plan.payoff_at_expiry(115.0) - (-1.0)).abs() < 1e-9);
        let be = plan.breakevens(80.0, 120.0, 400);
        assert_eq!(be.len(), 2);
        assert!((be[0] - 91.0).abs() < 0.05);
        assert!((be[1] - 109.0).abs() < 0.05);
    }
}
