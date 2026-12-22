//! Option pricing (Black-76 and Black-Scholes-Merton), implied volatility solver,
//! analytic Greeks, and multi-leg strategy payoff/valuation.
//!
//! Pure math, zero GPU/I/O dependencies so it runs identically in native Rust and WASM.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use serde::{Deserialize, Serialize};

pub mod analysis;
pub mod chain;
pub mod strategy;
pub mod templates;
pub use analysis::{Analysis, Request, analyze};
pub use templates::{Market, PayoffStats, Strategy};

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

/// Standard normal CDF, via `erfc` (full double precision, accurate in the tails).
#[inline]
pub fn norm_cdf(x: f64) -> f64 {
    0.5 * libm::erfc(-x * FRAC_1_SQRT_2)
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
        return Greeks {
            price,
            delta,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
        };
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
    Greeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho,
    }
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
        return Greeks {
            price,
            delta,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
        };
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
            -spot * eq * pdf * sigma / (2.0 * sqrt_t) + r * strike * er * nmd2
                - q * spot * eq * nmd1,
            -strike * t * er * nmd2,
        ),
    };
    let gamma = eq * pdf / (spot * v);
    let vega = spot * eq * pdf * sqrt_t;
    Greeks {
        price,
        delta,
        gamma,
        vega,
        theta,
        rho,
    }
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
        let mut net = Greeks {
            price: 0.0,
            delta: 0.0,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
        };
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

    /// Expiry breakeven prices in `[lo, hi]`. The expiry P&L is linear between
    /// strikes, so roots are found exactly between the strikes (and the bounds);
    /// `steps` is unused and kept for compatibility.
    pub fn breakevens(&self, lo: f64, hi: f64, _steps: usize) -> Vec<f64> {
        if hi <= lo {
            return Vec::new();
        }
        let mut knots: Vec<f64> = self
            .legs
            .iter()
            .map(|l| l.strike)
            .filter(|&k| k > lo && k < hi)
            .collect();
        knots.push(lo);
        knots.push(hi);
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        roots(&knots, |x| self.payoff_at_expiry(x))
    }

    /// Exact expiry figures: entry cash flow, maximum profit and loss (`None`
    /// when unlimited) and every breakeven, for an underlying from 0 upwards.
    pub fn expiry(&self) -> Expiry {
        let net_entry_cashflow = self.legs.iter().map(|l| -l.qty * l.entry_price).sum();
        let mut knots: Vec<f64> = self
            .legs
            .iter()
            .map(|l| l.strike)
            .filter(|&k| k > 0.0)
            .collect();
        knots.push(0.0);
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        let top = *knots.last().unwrap_or(&0.0);
        // Past the highest strike only calls move: slope = net call quantity.
        let slope: f64 = self
            .legs
            .iter()
            .filter(|l| l.kind == OptionType::Call)
            .map(|l| l.qty)
            .sum();
        let ys: Vec<f64> = knots.iter().map(|&x| self.payoff_at_expiry(x)).collect();
        let fin_max = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let fin_min = ys.iter().copied().fold(f64::INFINITY, f64::min);
        let flat = slope.abs() < 1e-12;
        let mut breakevens = roots(&knots, |x| self.payoff_at_expiry(x));
        // A root on the final ray, past the highest strike.
        let y_top = self.payoff_at_expiry(top);
        if !flat && y_top != 0.0 && y_top.signum() != slope.signum() {
            breakevens.push(top - y_top / slope);
        }
        Expiry {
            net_entry_cashflow,
            max_profit: if slope > 1e-12 { None } else { Some(fin_max) },
            max_loss: if slope < -1e-12 { None } else { Some(fin_min) },
            breakevens,
        }
    }
}

/// Exact expiry figures of a plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expiry {
    /// Negative = debit paid, positive = credit received.
    pub net_entry_cashflow: f64,
    /// `None`: unlimited.
    pub max_profit: Option<f64>,
    /// `None`: unlimited.
    pub max_loss: Option<f64>,
    pub breakevens: Vec<f64>,
}

/// Roots of a function that is linear between consecutive `knots`. A stretch
/// lying on zero counts once, at its start.
fn roots(knots: &[f64], f: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    let ys: Vec<f64> = knots.iter().map(|&x| f(x)).collect();
    let eps = 1e-9 * ys.iter().fold(1.0_f64, |m, y| m.max(y.abs()));
    for i in 0..knots.len() {
        let (x, y) = (knots[i], ys[i]);
        if y.abs() <= eps {
            if i == 0 || ys[i - 1].abs() > eps {
                out.push(x);
            }
        } else if i > 0 && ys[i - 1].abs() > eps && ys[i - 1].signum() != y.signum() {
            let (x0, y0) = (knots[i - 1], ys[i - 1]);
            out.push(x0 + (x - x0) * (-y0 / (y - y0)));
        }
    }
    out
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
        assert!(
            (g.delta - fd_delta).abs() < 1e-4,
            "delta {} vs fd {}",
            g.delta,
            fd_delta
        );
        assert!(
            (g.gamma - fd_gamma).abs() < 1e-3,
            "gamma {} vs fd {}",
            g.gamma,
            fd_gamma
        );

        let dv = 1e-3;
        let v_up = bsm(OptionType::Call, s, k, t, r, q, sig + dv).price;
        let v_dn = bsm(OptionType::Call, s, k, t, r, q, sig - dv).price;
        assert!((g.vega - (v_up - v_dn) / (2.0 * dv)).abs() < 1e-3);
    }

    #[test]
    fn iron_condor_payoff_and_breakevens() {
        let plan = Plan {
            legs: vec![
                Leg {
                    kind: OptionType::Put,
                    strike: 90.0,
                    qty: 1.0,
                    entry_price: 1.0,
                    iv: 0.2,
                },
                Leg {
                    kind: OptionType::Put,
                    strike: 95.0,
                    qty: -1.0,
                    entry_price: 3.0,
                    iv: 0.2,
                },
                Leg {
                    kind: OptionType::Call,
                    strike: 105.0,
                    qty: -1.0,
                    entry_price: 3.0,
                    iv: 0.2,
                },
                Leg {
                    kind: OptionType::Call,
                    strike: 110.0,
                    qty: 1.0,
                    entry_price: 1.0,
                    iv: 0.2,
                },
            ],
        };
        // Net credit = 4.0, wing width = 5.0 -> max loss = -1.0, breakevens at 91 and 109.
        assert!((plan.payoff_at_expiry(100.0) - 4.0).abs() < 1e-9);
        assert!((plan.payoff_at_expiry(85.0) - (-1.0)).abs() < 1e-9);
        assert!((plan.payoff_at_expiry(115.0) - (-1.0)).abs() < 1e-9);
        let be = plan.breakevens(80.0, 120.0, 400);
        assert_eq!(be.len(), 2);
        assert!((be[0] - 91.0).abs() < 1e-9);
        assert!((be[1] - 109.0).abs() < 1e-9);
        let e = plan.expiry();
        assert_eq!(e.breakevens.len(), 2);
        assert!((e.max_profit.unwrap() - 4.0).abs() < 1e-9);
        assert!((e.max_loss.unwrap() + 1.0).abs() < 1e-9);
        assert!((e.net_entry_cashflow - 4.0).abs() < 1e-9);
    }

    #[test]
    fn expiry_reports_unlimited_sides_and_exact_roots() {
        let leg = |kind, strike, qty, entry_price| Leg {
            kind,
            strike,
            qty,
            entry_price,
            iv: 0.2,
        };
        // Short straddle at 100 for 6: profit capped at 6, loss unlimited
        // upwards, breakevens 94 and 106, including the one past the strike.
        let short = Plan {
            legs: vec![
                leg(OptionType::Call, 100.0, -1.0, 3.0),
                leg(OptionType::Put, 100.0, -1.0, 3.0),
            ],
        };
        let e = short.expiry();
        assert_eq!(e.max_loss, None);
        assert!((e.max_profit.unwrap() - 6.0).abs() < 1e-12);
        assert_eq!(e.breakevens, vec![94.0, 106.0]);
        // Long call: unlimited profit, loss the premium, one breakeven.
        let long = Plan {
            legs: vec![leg(OptionType::Call, 100.0, 1.0, 5.0)],
        };
        let e = long.expiry();
        assert_eq!(e.max_profit, None);
        assert_eq!(e.max_loss, Some(-5.0));
        assert_eq!(e.breakevens, vec![105.0]);
        // A breakeven exactly on a strike is found once.
        let at = Plan {
            legs: vec![
                leg(OptionType::Call, 100.0, 1.0, 0.0),
                leg(OptionType::Put, 100.0, 1.0, 0.0),
            ],
        };
        assert_eq!(at.expiry().breakevens, vec![100.0]);
    }

    #[test]
    fn norm_cdf_is_accurate() {
        // Reference values of the standard normal CDF.
        for (x, want) in [
            (0.0, 0.5),
            (1.0, 0.841_344_746_068_542_9),
            (-1.96, 0.024_997_895_148_220_435),
            (-6.0, 9.865_876_450_376_946e-10),
        ] {
            let got = norm_cdf(x);
            assert!(
                ((got - want) / want).abs() < 1e-12,
                "N({x}) = {got}, want {want}"
            );
        }
    }
}
