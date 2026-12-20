//! Everything the payoff view shows for one strategy, computed in one call so
//! the UI (through WASM) and the tests use the same numbers.

use serde::{Deserialize, Serialize};

use crate::templates::{Market, Strategy};
use crate::{Expiry, Greeks, Leg, Plan};

/// Inputs of the payoff view. Percentages are in percent (15 = 15%).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub strategy: Strategy,
    pub forward: f64,
    /// Days to expiry.
    pub dte: f64,
    pub iv_pct: f64,
    /// Shift of every leg's IV for the T+0 view, percentage points.
    #[serde(default)]
    pub iv_shift_pct: f64,
    pub rate_pct: f64,
    /// Units per lot (P&L is for one lot of each leg).
    pub lot: f64,
    /// Distance between strikes of the legs.
    pub width: f64,
    /// Strike interval the at-the-money strike is rounded to (0: no rounding).
    #[serde(default)]
    pub strike_step: f64,
    /// Points on the payoff curves.
    #[serde(default = "d_points")]
    pub points: usize,
}

fn d_points() -> usize {
    141
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analysis {
    pub atm: f64,
    pub legs: Vec<Leg>,
    pub lo: f64,
    pub hi: f64,
    pub xs: Vec<f64>,
    /// P&L at expiry at each of `xs`.
    pub expiry_pnl: Vec<f64>,
    /// P&L now (T+0, Black-76 with the IV shift) at each of `xs`.
    pub now_pnl: Vec<f64>,
    pub expiry: Expiry,
    /// Net Greeks at the forward (vega per 1.00 vol, theta per year).
    pub greeks: Greeks,
    /// P&L grid: rows are prices (high to low), columns days to expiry.
    pub heat_prices: Vec<f64>,
    pub heat_days: Vec<f64>,
    pub heat: Vec<Vec<f64>>,
}

/// A strike interval suited to a price: 1, 2.5 or 5 times a power of ten,
/// near 0.2% of it (50 for 24,000; 2.5 for 1,250).
pub fn strike_step(price: f64) -> f64 {
    nice(price * 0.002)
}

/// A leg width suited to a price: near 2% of it (500 for 24,000; 25 for 1,250).
pub fn default_width(price: f64) -> f64 {
    nice(price * 0.02)
}

fn nice(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    let m = x / p;
    let k = if m < 1.75 {
        1.0
    } else if m < 3.75 {
        2.5
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    k * p
}

pub fn analyze(q: &Request) -> Result<Analysis, String> {
    let positive = |x: f64| x.is_finite() && x > 0.0;
    if !positive(q.forward) {
        return Err("forward must be positive".into());
    }
    if !positive(q.width) || !positive(q.lot) || !positive(q.iv_pct) {
        return Err("width, lot and IV must be positive".into());
    }
    let t = q.dte.max(0.0) / 365.0;
    let r = q.rate_pct / 100.0;
    let shift = q.iv_shift_pct / 100.0;
    let atm = if q.strike_step > 0.0 {
        (q.forward / q.strike_step).round() * q.strike_step
    } else {
        q.forward
    };
    let m = Market {
        forward: q.forward,
        t,
        r,
        iv: q.iv_pct / 100.0,
        lot: q.lot,
    };
    let plan: Plan = q.strategy.build(m, atm, q.width);
    let span = (3.0 * q.width).max(0.08 * q.forward);
    let (lo, hi) = ((q.forward - span).max(0.0), q.forward + span);
    let n = q.points.clamp(2, 2001);
    let xs: Vec<f64> = (0..n)
        .map(|i| lo + (hi - lo) * i as f64 / (n - 1) as f64)
        .collect();
    let now = |x: f64, t: f64| -> f64 {
        if t <= 0.0 {
            plan.payoff_at_expiry(x)
        } else {
            plan.value_black76(x, t, r, shift).price
        }
    };
    let expiry_pnl = xs.iter().map(|&x| plan.payoff_at_expiry(x)).collect();
    let now_pnl = xs.iter().map(|&x| now(x, t)).collect();
    let greeks = plan.value_black76(q.forward, t, r, shift);
    let mut heat_days: Vec<f64> = [q.dte, (q.dte * 0.66).round(), (q.dte * 0.33).round(), 0.0]
        .into_iter()
        .map(|d| d.max(0.0))
        .collect();
    heat_days.dedup();
    let heat_prices: Vec<f64> = (0..7).map(|i| hi - (hi - lo) * i as f64 / 6.0).collect();
    let heat = heat_prices
        .iter()
        .map(|&px| heat_days.iter().map(|&d| now(px, d / 365.0)).collect())
        .collect();
    Ok(Analysis {
        atm,
        expiry: plan.expiry(),
        legs: plan.legs,
        lo,
        hi,
        xs,
        expiry_pnl,
        now_pnl,
        greeks,
        heat_prices,
        heat_days,
        heat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(strategy: Strategy, forward: f64) -> Request {
        Request {
            strategy,
            forward,
            dte: 30.0,
            iv_pct: 15.0,
            iv_shift_pct: 0.0,
            rate_pct: 6.5,
            lot: 1.0,
            width: default_width(forward),
            strike_step: strike_step(forward),
            points: 141,
        }
    }

    #[test]
    fn steps_suit_the_price() {
        assert_eq!(strike_step(24_000.0), 50.0);
        assert_eq!(default_width(24_000.0), 500.0);
        assert_eq!(strike_step(1_244.0), 2.5);
        assert_eq!(default_width(1_244.0), 25.0);
    }

    #[test]
    fn iron_condor_matches_hand_figures() {
        let a = analyze(&req(Strategy::IronCondor, 24_000.0)).unwrap();
        assert_eq!(a.atm, 24_000.0);
        let strikes: Vec<f64> = a.legs.iter().map(|l| l.strike).collect();
        assert_eq!(strikes, vec![23_000.0, 23_500.0, 24_500.0, 25_000.0]);
        let e = &a.expiry;
        let credit = e.net_entry_cashflow;
        assert!(credit > 0.0);
        // Max profit is the credit; max loss is the wing (500) minus the credit.
        assert!((e.max_profit.unwrap() - credit).abs() < 1e-9);
        assert!((e.max_loss.unwrap() - (credit - 500.0)).abs() < 1e-9);
        assert!((e.breakevens[0] - (23_500.0 - credit)).abs() < 1e-9);
        assert!((e.breakevens[1] - (24_500.0 + credit)).abs() < 1e-9);
        // The heatmap's expiry column is the expiry payoff.
        let last = a.heat_days.len() - 1;
        assert_eq!(a.heat_days[last], 0.0);
        assert_eq!(a.heat_days.len(), a.heat[0].len());
    }

    #[test]
    fn a_stock_gets_stock_sized_strikes_and_unlimited_sides_show() {
        let a = analyze(&req(Strategy::ShortStraddle, 1_244.0)).unwrap();
        assert_eq!(a.atm, 1_245.0);
        assert_eq!(a.expiry.max_loss, None);
        assert!(a.expiry.max_profit.unwrap() > 0.0);
        assert!(a.lo > 0.0 && a.hi < 1_500.0);
        let j = serde_json::to_value(&a).unwrap();
        assert!(j["expiry"]["maxLoss"].is_null());
    }

    #[test]
    fn bad_inputs_are_errors() {
        let mut q = req(Strategy::IronFly, 24_000.0);
        q.forward = 0.0;
        assert!(analyze(&q).is_err());
    }
}
