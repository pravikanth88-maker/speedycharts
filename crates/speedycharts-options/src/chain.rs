//! Option chain analytics: implied volatilities and Greeks from prices, put-call ratio,
//! max pain and gamma exposure (docs/ARCHITECTURE.md section 17.3).

use crate::{OptionType, black76, implied_vol_black76, intrinsic};
use serde::{Deserialize, Serialize};

/// One option as quoted. Zero or missing prices mean "none".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Quote {
    pub strike: f64,
    /// True for a call.
    pub call: bool,
    pub last: f64,
    pub bid: f64,
    pub ask: f64,
    pub volume: f64,
    /// Open interest, units.
    pub oi: f64,
    /// Change in open interest since the previous day, when the source has it.
    pub oi_change: Option<f64>,
}

impl Quote {
    /// The price to value it at: mid when both sides are quoted and close, else last.
    pub fn price(&self) -> Option<f64> {
        if self.bid > 0.0 && self.ask >= self.bid {
            let mid = 0.5 * (self.bid + self.ask);
            if self.ask - self.bid <= 0.25 * mid || self.last <= 0.0 {
                return Some(mid);
            }
        }
        (self.last > 0.0).then_some(self.last)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainRequest {
    pub spot: f64,
    /// Price of the future of the same expiry, if there is one.
    #[serde(default)]
    pub future: Option<f64>,
    pub days: f64,
    pub rate_pct: f64,
    pub quotes: Vec<Quote>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub price: Option<f64>,
    pub iv: Option<f64>,
    pub delta: Option<f64>,
    pub gamma: Option<f64>,
    pub volume: f64,
    pub oi: f64,
    pub oi_change: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub strike: f64,
    pub call: Side,
    pub put: Side,
    /// IV of the out-of-the-money side: the smile.
    pub iv: Option<f64>,
    /// Change in dealers' delta, in currency, for a 1% move, if they are long every
    /// call and short every put.
    pub gex: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainAnalysis {
    pub forward: f64,
    /// "future", "parity" (implied from calls and puts) or "spot".
    pub forward_from: &'static str,
    pub atm_strike: f64,
    pub atm_iv: Option<f64>,
    pub pcr_oi: Option<f64>,
    pub pcr_volume: Option<f64>,
    /// The settlement price at which all open options together pay the least.
    pub max_pain: Option<f64>,
    pub total_gex: f64,
    pub rows: Vec<Row>,
}

pub fn analyze_chain(q: &ChainRequest) -> Result<ChainAnalysis, String> {
    if !(q.spot.is_finite() && q.spot > 0.0) {
        return Err("the underlying's price must be positive".into());
    }
    let t = q.days.max(0.02) / 365.0;
    let r = q.rate_pct / 100.0;
    let mut strikes: Vec<f64> = q
        .quotes
        .iter()
        .map(|x| x.strike)
        .filter(|k| k.is_finite() && *k > 0.0)
        .collect();
    strikes.sort_by(f64::total_cmp);
    strikes.dedup();
    if strikes.is_empty() {
        return Err("the chain has no strikes".into());
    }
    let find = |k: f64, call: bool| q.quotes.iter().find(|x| x.strike == k && x.call == call);

    // Put-call parity at the five strikes nearest the money; the median shrugs off a
    // stale price.
    let parity = || {
        let mut near: Vec<f64> = strikes.clone();
        near.sort_by(|a, b| (a - q.spot).abs().total_cmp(&(b - q.spot).abs()));
        let mut f: Vec<f64> = near
            .iter()
            .filter_map(|&k| {
                let (c, p) = (find(k, true)?.price()?, find(k, false)?.price()?);
                Some(k + (r * t).exp() * (c - p))
            })
            .take(5)
            .collect();
        f.sort_by(f64::total_cmp);
        (!f.is_empty()).then(|| f[f.len() / 2])
    };
    let (forward, forward_from) = match q.future.filter(|f| f.is_finite() && *f > 0.0) {
        Some(f) => (f, "future"),
        None => parity()
            .filter(|f| (f / q.spot - 1.0).abs() < 0.2)
            .map_or((q.spot, "spot"), |f| (f, "parity")),
    };

    let side = |k: f64, call: bool| -> Side {
        let Some(x) = find(k, call) else {
            return Side::default();
        };
        let kind = if call {
            OptionType::Call
        } else {
            OptionType::Put
        };
        let price = x.price();
        let iv = price.and_then(|p| implied_vol_black76(kind, forward, k, t, r, p));
        let g = iv.map(|v| black76(kind, forward, k, t, r, v));
        Side {
            price,
            iv,
            delta: g.map(|g| g.delta),
            gamma: g.map(|g| g.gamma),
            volume: x.volume,
            oi: x.oi,
            oi_change: x.oi_change,
        }
    };
    let rows: Vec<Row> = strikes
        .iter()
        .map(|&k| {
            let (call, put) = (side(k, true), side(k, false));
            let (otm, other) = if k >= forward {
                (call.iv, put.iv)
            } else {
                (put.iv, call.iv)
            };
            let g = |s: &Side| s.gamma.unwrap_or(0.0) * s.oi;
            Row {
                strike: k,
                iv: otm.or(other),
                gex: (g(&call) - g(&put)) * forward * forward * 0.01,
                call,
                put,
            }
        })
        .collect();

    // At-the-money volatility, between the two strikes around the forward.
    let known: Vec<(f64, f64)> = rows
        .iter()
        .filter_map(|x| Some((x.strike, x.iv?)))
        .collect();
    let i = known.partition_point(|x| x.0 < forward);
    let atm_iv = match (i.checked_sub(1).map(|j| known[j]), known.get(i)) {
        (Some(a), Some(b)) => Some(a.1 + (b.1 - a.1) * (forward - a.0) / (b.0 - a.0)),
        (Some(a), None) => Some(a.1),
        (None, Some(b)) => Some(b.1),
        (None, None) => None,
    };
    let sum = |f: &dyn Fn(&Row) -> f64| rows.iter().map(f).sum::<f64>();
    let ratio = |p: f64, c: f64| (c > 0.0).then_some(p / c);
    let pain = |s: f64| -> f64 {
        rows.iter()
            .map(|x| {
                x.call.oi * intrinsic(OptionType::Call, s, x.strike)
                    + x.put.oi * intrinsic(OptionType::Put, s, x.strike)
            })
            .sum()
    };
    let has_oi = rows.iter().any(|x| x.call.oi > 0.0 || x.put.oi > 0.0);
    Ok(ChainAnalysis {
        forward,
        forward_from,
        atm_strike: strikes
            .iter()
            .copied()
            .min_by(|a, b| (a - forward).abs().total_cmp(&(b - forward).abs()))
            .unwrap_or(forward),
        atm_iv,
        pcr_oi: ratio(sum(&|x| x.put.oi), sum(&|x| x.call.oi)),
        pcr_volume: ratio(sum(&|x| x.put.volume), sum(&|x| x.call.volume)),
        max_pain: has_oi
            .then(|| {
                strikes
                    .iter()
                    .copied()
                    .min_by(|a, b| pain(*a).total_cmp(&pain(*b)))
            })
            .flatten(),
        total_gex: sum(&|x| x.gex),
        rows,
    })
}

/// Where today's volatility stands in its own history: (rank, percentile), 0 to 100.
/// Rank is the position between the lowest and highest; percentile the share of days
/// below.
pub fn iv_rank(history: &[f64], now: f64) -> Option<(f64, f64)> {
    let h: Vec<f64> = history.iter().copied().filter(|v| v.is_finite()).collect();
    if h.len() < 2 || !now.is_finite() {
        return None;
    }
    let (lo, hi) = h
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    let rank = if hi > lo {
        ((now - lo) / (hi - lo)).clamp(0.0, 1.0) * 100.0
    } else {
        50.0
    };
    let below = h.iter().filter(|&&v| v < now).count();
    Some((rank, below as f64 / h.len() as f64 * 100.0))
}

/// American option price by a Leisen-Reimer binomial tree (`steps` is made odd).
/// `q` is the continuous dividend yield; for an option on a future pass `q = r`.
#[allow(clippy::too_many_arguments)]
pub fn american(
    kind: OptionType,
    spot: f64,
    strike: f64,
    t: f64,
    r: f64,
    q: f64,
    sigma: f64,
    steps: usize,
) -> f64 {
    if t <= 0.0 || sigma <= 0.0 {
        return intrinsic(kind, spot, strike);
    }
    let n = steps.clamp(3, 5001) | 1;
    let dt = t / n as f64;
    let sq = sigma * t.sqrt();
    let d1 = ((spot / strike).ln() + (r - q + 0.5 * sigma * sigma) * t) / sq;
    // Peizer-Pratt inversion: tree probabilities that converge smoothly.
    let pp = |z: f64| {
        let nf = n as f64;
        let x = z / (nf + 1.0 / 3.0 + 0.1 / (nf + 1.0));
        0.5 + z.signum() * 0.5 * (1.0 - (-x * x * (nf + 1.0 / 6.0)).exp()).sqrt()
    };
    let (p1, p) = (pp(d1), pp(d1 - sq));
    let grow = ((r - q) * dt).exp();
    let up = grow * p1 / p;
    let down = grow * (1.0 - p1) / (1.0 - p);
    let disc = (-r * dt).exp();
    let at = |i: usize, ups: usize| spot * up.powi(ups as i32) * down.powi((i - ups) as i32);
    let mut v: Vec<f64> = (0..=n).map(|u| intrinsic(kind, at(n, u), strike)).collect();
    for i in (0..n).rev() {
        for u in 0..=i {
            let hold = disc * (p * v[u + 1] + (1.0 - p) * v[u]);
            v[u] = hold.max(intrinsic(kind, at(i, u), strike));
        }
    }
    v[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain priced at a known smile around a forward of 24,120.
    fn chain(future: Option<f64>) -> ChainRequest {
        let (f, t, r) = (24_120.0, 20.0 / 365.0, 0.065);
        let quotes = (0..41)
            .flat_map(|i| {
                let k = 23_000.0 + 50.0 * i as f64;
                [true, false].map(|call| {
                    let kind = if call {
                        OptionType::Call
                    } else {
                        OptionType::Put
                    };
                    let p = black76(kind, f, k, t, r, smile(k)).price;
                    Quote {
                        strike: k,
                        call,
                        last: p,
                        bid: p * 0.99,
                        ask: p * 1.01,
                        volume: 10.0,
                        oi: if call { 100.0 } else { 150.0 },
                        oi_change: None,
                    }
                })
            })
            .collect();
        ChainRequest {
            spot: 24_050.0,
            future,
            days: 20.0,
            rate_pct: 6.5,
            quotes,
        }
    }

    fn smile(k: f64) -> f64 {
        0.14 + 2e-9 * (k - 24_200.0).powi(2)
    }

    #[test]
    fn recovers_the_forward_and_the_smile() {
        for (fut, from) in [(None, "parity"), (Some(24_120.0), "future")] {
            let a = analyze_chain(&chain(fut)).unwrap();
            assert_eq!(a.forward_from, from);
            assert!((a.forward - 24_120.0).abs() < 1e-6, "{}", a.forward);
            for row in &a.rows {
                assert!((row.iv.unwrap() - smile(row.strike)).abs() < 1e-7);
            }
            assert!((a.atm_iv.unwrap() - smile(24_120.0)).abs() < 1e-5);
            assert_eq!(a.pcr_oi, Some(1.5));
            assert_eq!(a.pcr_volume, Some(1.0));
            assert_eq!(a.atm_strike, 24_100.0);
        }
    }

    #[test]
    fn max_pain_by_hand() {
        let q = |strike, call, oi| Quote {
            strike,
            call,
            oi,
            last: 1.0,
            ..Default::default()
        };
        let req = ChainRequest {
            spot: 100.0,
            future: None,
            days: 5.0,
            rate_pct: 0.0,
            quotes: vec![
                q(90.0, false, 10.0),
                q(100.0, true, 50.0),
                q(100.0, false, 20.0),
                q(110.0, false, 40.0),
                q(110.0, true, 5.0),
            ],
        };
        // At 90: puts 100×20×… 10·20 + 20·40 = 1000; at 100: 10·40 = 400; at 110: 10·50 = 500.
        assert_eq!(analyze_chain(&req).unwrap().max_pain, Some(100.0));
    }

    #[test]
    fn broken_quotes_do_not_break_the_chain() {
        let mut c = chain(None);
        c.quotes[40].last = 0.0; // no price at all
        c.quotes[40].bid = 0.0;
        c.quotes[41].ask = 99_999.0; // absurd spread: the last price counts
        c.quotes[2].strike = f64::NAN;
        let a = analyze_chain(&c).unwrap();
        assert!((a.forward - 24_120.0).abs() < 5.0);
        c.quotes.clear();
        assert!(analyze_chain(&c).is_err());
    }

    #[test]
    fn ranks() {
        let h = [10.0, 12.0, 14.0, 20.0];
        assert_eq!(iv_rank(&h, 15.0), Some((50.0, 75.0)));
        assert_eq!(iv_rank(&h, 30.0), Some((100.0, 100.0)));
        assert_eq!(iv_rank(&[1.0], 1.0), None);
    }

    #[test]
    fn american_prices() {
        use crate::bsm;
        // Without dividends an American call is never exercised early.
        let c = american(OptionType::Call, 100.0, 95.0, 0.5, 0.05, 0.0, 0.25, 501);
        let e = bsm(OptionType::Call, 100.0, 95.0, 0.5, 0.05, 0.0, 0.25).price;
        assert!((c - e).abs() < 1e-4, "{c} {e}");
        // Hull's textbook put: S = K = 50, r = 10%, σ = 40%, five months: 4.28.
        let p = american(
            OptionType::Put,
            50.0,
            50.0,
            5.0 / 12.0,
            0.10,
            0.0,
            0.40,
            1001,
        );
        assert!((p - 4.28).abs() < 0.01, "{p}");
        // Deep in the money it is worth exercising now.
        assert_eq!(
            american(OptionType::Put, 10.0, 50.0, 1.0, 0.1, 0.0, 0.2, 101),
            40.0
        );
    }
}
