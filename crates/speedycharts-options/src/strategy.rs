//! General strategy plans: options of different expiries, futures and stock in one plan,
//! templates that pick strikes by rule, and everything the plan views show.

use crate::{Greeks, OptionType, black76, intrinsic, norm_cdf};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegKind {
    Call,
    Put,
    /// A future or the stock itself: worth the underlying's price.
    Future,
}

impl LegKind {
    fn option(self) -> Option<OptionType> {
        match self {
            LegKind::Call => Some(OptionType::Call),
            LegKind::Put => Some(OptionType::Put),
            LegKind::Future => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanLeg {
    pub kind: LegKind,
    /// Ignored for futures.
    #[serde(default)]
    pub strike: f64,
    /// Units, positive bought, negative sold.
    pub qty: f64,
    pub entry_price: f64,
    /// Volatility as a fraction (0.15 = 15%).
    #[serde(default)]
    pub iv: f64,
    /// Days to this leg's expiry. Ignored for futures.
    #[serde(default)]
    pub days: f64,
}

impl PlanLeg {
    /// Value of one unit `ahead` days from now with the underlying at `f`. A leg that has
    /// expired by then is worth its intrinsic value at that price.
    fn value(&self, f: f64, ahead: f64, r: f64, shift: f64) -> Greeks {
        let flat = |price: f64, delta: f64| Greeks {
            price,
            delta,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
        };
        let Some(kind) = self.kind.option() else {
            return flat(f, 1.0);
        };
        let t = (self.days - ahead) / 365.0;
        if t <= 1e-9 || f <= 0.0 {
            let itm = match kind {
                OptionType::Call => f > self.strike,
                OptionType::Put => f < self.strike,
            };
            let sign = if kind == OptionType::Call { 1.0 } else { -1.0 };
            return flat(
                intrinsic(kind, f, self.strike),
                if itm { sign } else { 0.0 },
            );
        }
        black76(kind, f, self.strike, t, r, (self.iv + shift).max(1e-4))
    }
}

/// How much higher the forward of a later expiry stands than the first one's: interest
/// between the two dates.
fn carry(days: f64, first: f64, r: f64) -> f64 {
    (r * (days - first).max(0.0) / 365.0).exp()
}

/// Days to the first option expiry, if the plan has options.
fn first_expiry(legs: &[PlanLeg]) -> Option<f64> {
    legs.iter()
        .filter(|l| l.kind != LegKind::Future)
        .map(|l| l.days.max(0.0))
        .min_by(f64::total_cmp)
}

/// Net P&L and Greeks of the legs. `f` is the forward of the first expiry; later ones
/// stand higher by interest.
pub fn net(legs: &[PlanLeg], f: f64, ahead: f64, r: f64, shift: f64) -> Greeks {
    let mut n = Greeks {
        price: 0.0,
        delta: 0.0,
        gamma: 0.0,
        vega: 0.0,
        theta: 0.0,
        rho: 0.0,
    };
    let first = first_expiry(legs).unwrap_or(0.0);
    for l in legs {
        let up = if l.kind == LegKind::Future {
            1.0
        } else {
            carry(l.days, first, r)
        };
        let mut g = l.value(f * up, ahead, r, shift);
        g.delta *= up;
        g.gamma *= up * up;
        n.price += l.qty * (g.price - l.entry_price);
        n.delta += l.qty * g.delta;
        n.gamma += l.qty * g.gamma;
        n.vega += l.qty * g.vega;
        n.theta += l.qty * g.theta;
        n.rho += l.qty * g.rho;
    }
    n
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    pub legs: Vec<PlanLeg>,
    pub forward: f64,
    pub rate_pct: f64,
    /// Shift of every leg's IV, percentage points.
    #[serde(default)]
    pub iv_shift_pct: f64,
    /// Days from now at which the "now" curves and Greeks are valued.
    #[serde(default)]
    pub ahead: f64,
    /// Price range; worked out from the strikes and expected move when absent.
    #[serde(default)]
    pub lo: Option<f64>,
    #[serde(default)]
    pub hi: Option<f64>,
    #[serde(default = "points")]
    pub points: usize,
    /// Rows and columns of the price × days grid.
    #[serde(default = "rows")]
    pub grid_rows: usize,
    #[serde(default = "cols")]
    pub grid_cols: usize,
}

fn points() -> usize {
    161
}
fn rows() -> usize {
    9
}
fn cols() -> usize {
    6
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanAnalysis {
    /// Days to the first option expiry: the end of the plan's views.
    pub horizon: f64,
    /// Every option expires then, so the figures below are exact. Otherwise later legs are
    /// valued by the model at that date and the figures are searched for within six
    /// expected moves.
    pub exact: bool,
    pub lo: f64,
    pub hi: f64,
    pub xs: Vec<f64>,
    pub expiry_pnl: Vec<f64>,
    pub now_pnl: Vec<f64>,
    pub delta: Vec<f64>,
    pub gamma: Vec<f64>,
    /// Per day.
    pub theta: Vec<f64>,
    /// Per volatility point.
    pub vega: Vec<f64>,
    /// At the forward: P&L now, and Greeks in the units above.
    pub now: Greeks,
    /// Positive: credit received at entry; futures cost nothing to enter.
    pub net_credit: f64,
    /// None: unlimited.
    pub max_profit: Option<f64>,
    pub max_loss: Option<f64>,
    pub breakevens: Vec<f64>,
    /// Model probability (risk-neutral, lognormal at `sigma`) of a profit at the horizon.
    pub profit_probability: Option<f64>,
    /// Average volatility of the option legs, for the bands and the probability.
    pub sigma: f64,
    /// Expected-move band half-widths in log terms: price × e^(±k × move).
    pub expected_move: f64,
    /// Grid rows are price edges high to low (one more than cells), columns day edges.
    pub grid_prices: Vec<f64>,
    pub grid_days: Vec<f64>,
    pub grid: Vec<Vec<f64>>,
}

pub fn analyze_plan(q: &PlanRequest) -> Result<PlanAnalysis, String> {
    let ok = |x: f64| x.is_finite() && x > 0.0;
    if !ok(q.forward) {
        return Err("the underlying's price must be positive".into());
    }
    if q.legs.is_empty() {
        return Err("a plan needs at least one leg".into());
    }
    if q.legs.len() > 40 {
        return Err("a plan can have at most 40 legs".into());
    }
    for l in &q.legs {
        let bad = !l.qty.is_finite()
            || l.qty == 0.0
            || !l.entry_price.is_finite()
            || (l.kind != LegKind::Future && !(ok(l.strike) && ok(l.iv) && l.days.is_finite()));
        if bad {
            return Err(
                "every leg needs a quantity, an entry price and, for options, a strike, IV and expiry"
                    .into(),
            );
        }
    }
    let r = q.rate_pct / 100.0;
    let shift = q.iv_shift_pct / 100.0;
    let options: Vec<&PlanLeg> = q
        .legs
        .iter()
        .filter(|l| l.kind != LegKind::Future)
        .collect();
    let horizon = first_expiry(&q.legs).unwrap_or(30.0);
    let exact = options.iter().all(|l| (l.days - horizon).abs() < 0.51);
    let weight: f64 = options.iter().map(|l| l.qty.abs()).sum();
    let sigma = if weight > 0.0 {
        options.iter().map(|l| l.qty.abs() * l.iv).sum::<f64>() / weight
    } else {
        0.2
    };
    let expected_move = sigma * (horizon / 365.0).sqrt();

    let end = |f: f64| {
        if exact {
            net(&q.legs, f, f64::INFINITY, r, shift).price
        } else {
            net(&q.legs, f, horizon, r, shift).price
        }
    };
    let mut knots: Vec<f64> = options.iter().map(|l| l.strike).collect();
    knots.push(0.0);
    knots.sort_by(f64::total_cmp);
    knots.dedup();
    let top = *knots.last().unwrap_or(&0.0);
    // Beyond every strike a call or future moves one for one, a put not at all.
    let slope: f64 = q
        .legs
        .iter()
        .filter(|l| l.kind != LegKind::Put)
        .map(|l| l.qty)
        .sum();
    let flat = slope.abs() < 1e-9;
    let far = if exact {
        top.max(q.forward) * 4.0
    } else {
        // Between knots the value is now a smooth curve: sample it densely, over prices
        // that can matter. (Much further out, interest on the later legs takes over.)
        let reach = (6.0 * expected_move.max(0.02)).exp();
        let bottom = q.forward.min(knots.get(1).copied().unwrap_or(q.forward)) / reach;
        let far = top.max(q.forward) * reach;
        knots[0] = bottom;
        knots.extend((1..800).map(|i| bottom + (far - bottom) * i as f64 / 800.0));
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        far
    };
    knots.push(far);
    let ys: Vec<f64> = knots.iter().map(|&x| end(x)).collect();
    let bounded = if flat { &ys[..] } else { &ys[..ys.len() - 1] };
    let max = bounded.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = bounded.iter().copied().fold(f64::INFINITY, f64::min);
    let eps = 1e-9 * ys.iter().fold(1.0f64, |m, y| m.max(y.abs()));
    let mut breakevens: Vec<f64> = Vec::new();
    for i in 0..knots.len() {
        if ys[i].abs() <= eps {
            if i > 0 && ys[i - 1].abs() > eps {
                breakevens.push(knots[i]);
            }
        } else if i > 0 && ys[i - 1].abs() > eps && ys[i - 1].signum() != ys[i].signum() {
            let (mut a, mut b) = (knots[i - 1], knots[i]);
            if exact {
                a += (b - a) * (-ys[i - 1] / (ys[i] - ys[i - 1]));
            } else {
                for _ in 0..60 {
                    let m = 0.5 * (a + b);
                    if end(m).signum() == ys[i - 1].signum() {
                        a = m;
                    } else {
                        b = m;
                    }
                }
            }
            breakevens.push(a);
        }
    }
    if !flat && ys[ys.len() - 1].signum() != slope.signum() {
        breakevens.push(far - ys[ys.len() - 1] / slope);
    }

    let profit_probability = (expected_move > 0.0).then(|| {
        let below = |x: f64| {
            if x <= 0.0 {
                return 0.0;
            }
            if !x.is_finite() {
                return 1.0;
            }
            norm_cdf(((x / q.forward).ln() + 0.5 * expected_move * expected_move) / expected_move)
        };
        let mut edges = vec![0.0];
        edges.extend(&breakevens);
        edges.push(f64::INFINITY);
        edges
            .windows(2)
            .filter(|w| {
                let mid = if w[1].is_finite() {
                    0.5 * (w[0] + w[1])
                } else {
                    w[0] * 1.5 + q.forward
                };
                end(mid) > eps
            })
            .map(|w| below(w[1]) - below(w[0]))
            .sum()
    });

    let (mut lo, mut hi) = (
        q.forward * (-2.5 * expected_move.max(0.02)).exp(),
        q.forward * (2.5 * expected_move.max(0.02)).exp(),
    );
    for l in &options {
        let pad = 0.02 * q.forward;
        lo = lo.min(l.strike - pad);
        hi = hi.max(l.strike + pad);
    }
    let lo = q.lo.filter(|v| v.is_finite()).unwrap_or(lo).max(0.0);
    let hi = q.hi.filter(|v| v.is_finite()).unwrap_or(hi);
    if hi <= lo {
        return Err("the price range is empty".into());
    }
    let n = q.points.clamp(2, 2001);
    let xs: Vec<f64> = (0..n)
        .map(|i| lo + (hi - lo) * i as f64 / (n - 1) as f64)
        .collect();
    let ahead = q.ahead.clamp(0.0, horizon);
    let curve: Vec<Greeks> = xs
        .iter()
        .map(|&x| per_day(net(&q.legs, x, ahead, r, shift)))
        .collect();
    let (gr, gc) = (q.grid_rows.clamp(1, 400), q.grid_cols.clamp(1, 400));
    let grid_prices: Vec<f64> = (0..=gr)
        .map(|i| hi - (hi - lo) * i as f64 / gr as f64)
        .collect();
    let grid_days: Vec<f64> = (0..=gc).map(|i| horizon * i as f64 / gc as f64).collect();
    let grid = grid_prices
        .windows(2)
        .map(|p| {
            let x = 0.5 * (p[0] + p[1]);
            grid_days
                .windows(2)
                .enumerate()
                // The last column is expiry itself.
                .map(|(i, d)| {
                    if i + 1 == gc {
                        end(x)
                    } else {
                        net(&q.legs, x, 0.5 * (d[0] + d[1]), r, shift).price
                    }
                })
                .collect()
        })
        .collect();
    Ok(PlanAnalysis {
        horizon,
        exact,
        lo,
        hi,
        expiry_pnl: xs.iter().map(|&x| end(x)).collect(),
        now_pnl: curve.iter().map(|g| g.price).collect(),
        delta: curve.iter().map(|g| g.delta).collect(),
        gamma: curve.iter().map(|g| g.gamma).collect(),
        theta: curve.iter().map(|g| g.theta).collect(),
        vega: curve.iter().map(|g| g.vega).collect(),
        now: per_day(net(&q.legs, q.forward, ahead, r, shift)),
        net_credit: options.iter().map(|l| -l.qty * l.entry_price).sum(),
        max_profit: (flat || slope < 0.0).then_some(max),
        max_loss: (flat || slope > 0.0).then_some(min),
        breakevens,
        profit_probability,
        sigma,
        expected_move,
        xs,
        grid_prices,
        grid_days,
        grid,
    })
}

/// Theta per day and vega per volatility point.
fn per_day(mut g: Greeks) -> Greeks {
    g.theta /= 365.0;
    g.vega /= 100.0;
    g
}

/// P&L of a plan along a price path: `(days since entry, price)` points. For replaying what
/// happened; IVs stay as entered.
pub fn path_pnl(legs: &[PlanLeg], rate_pct: f64, path: &[(f64, f64)]) -> Vec<f64> {
    path.iter()
        .map(|&(d, x)| net(legs, x, d, rate_pct / 100.0, 0.0).price)
        .collect()
}

/// How a template picks its nearest strikes; further ones follow at `width`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "by", content = "value")]
pub enum Pick {
    /// One `width` from at the money.
    #[default]
    Offset,
    /// The strike whose |delta| is nearest (0.16 for "the 16-delta strangle").
    Delta(f64),
    /// The strike whose price is nearest.
    Premium(f64),
}

/// A strike on offer, with what is known about it.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub strike: f64,
    pub call: Option<f64>,
    pub put: Option<f64>,
    pub call_iv: Option<f64>,
    pub put_iv: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateRequest {
    pub template: String,
    pub forward: f64,
    pub days: f64,
    /// Expiry of the later leg of a calendar.
    #[serde(default)]
    pub far_days: f64,
    pub iv_pct: f64,
    pub rate_pct: f64,
    /// Units per lot.
    pub lot: f64,
    pub width: f64,
    pub strike_step: f64,
    #[serde(default)]
    pub pick: Pick,
    /// The chain of the nearer expiry; without it strikes are multiples of the step and
    /// prices come from the model at `iv_pct`.
    #[serde(default)]
    pub strikes: Vec<Listed>,
}

/// Templates: id, name, and legs as (kind, strike in widths from the money, lots, far expiry).
pub type TemplateLeg = (LegKind, f64, f64, bool);
use LegKind::{Call as C, Future as F, Put as P};
#[rustfmt::skip]
pub const TEMPLATES: &[(&str, &str, &[TemplateLeg])] = &[
    ("iron_condor", "Iron condor", &[(P, -2.0, 1.0, false), (P, -1.0, -1.0, false), (C, 1.0, -1.0, false), (C, 2.0, 1.0, false)]),
    ("iron_fly", "Iron fly", &[(P, -1.0, 1.0, false), (P, 0.0, -1.0, false), (C, 0.0, -1.0, false), (C, 1.0, 1.0, false)]),
    ("short_strangle", "Short strangle", &[(P, -1.0, -1.0, false), (C, 1.0, -1.0, false)]),
    ("long_strangle", "Long strangle", &[(P, -1.0, 1.0, false), (C, 1.0, 1.0, false)]),
    ("short_straddle", "Short straddle", &[(P, 0.0, -1.0, false), (C, 0.0, -1.0, false)]),
    ("long_straddle", "Long straddle", &[(P, 0.0, 1.0, false), (C, 0.0, 1.0, false)]),
    ("bull_call_spread", "Bull call spread", &[(C, 0.0, 1.0, false), (C, 1.0, -1.0, false)]),
    ("bear_put_spread", "Bear put spread", &[(P, 0.0, 1.0, false), (P, -1.0, -1.0, false)]),
    ("bull_put_spread", "Bull put spread", &[(P, -1.0, -1.0, false), (P, -2.0, 1.0, false)]),
    ("bear_call_spread", "Bear call spread", &[(C, 1.0, -1.0, false), (C, 2.0, 1.0, false)]),
    ("long_butterfly", "Long call butterfly", &[(C, -1.0, 1.0, false), (C, 0.0, -2.0, false), (C, 1.0, 1.0, false)]),
    ("call_ratio", "Call ratio spread", &[(C, 0.0, 1.0, false), (C, 1.0, -2.0, false)]),
    ("put_ratio", "Put ratio spread", &[(P, 0.0, 1.0, false), (P, -1.0, -2.0, false)]),
    ("call_calendar", "Call calendar", &[(C, 0.0, -1.0, false), (C, 0.0, 1.0, true)]),
    ("put_calendar", "Put calendar", &[(P, 0.0, -1.0, false), (P, 0.0, 1.0, true)]),
    ("covered_call", "Covered call", &[(F, 0.0, 1.0, false), (C, 1.0, -1.0, false)]),
    ("protective_put", "Protective put", &[(F, 0.0, 1.0, false), (P, -1.0, 1.0, false)]),
    ("collar", "Collar", &[(F, 0.0, 1.0, false), (P, -1.0, 1.0, false), (C, 1.0, -1.0, false)]),
];

/// The legs of a template on this market.
pub fn build_template(q: &TemplateRequest) -> Result<Vec<PlanLeg>, String> {
    let ok = |x: f64| x.is_finite() && x > 0.0;
    if ![q.forward, q.iv_pct, q.lot, q.width, q.strike_step]
        .iter()
        .all(|&x| ok(x))
        || q.days.is_nan()
        || q.days < 0.0
    {
        return Err("price, IV, lot, width and strike step must be positive".into());
    }
    let (_, _, shape) = TEMPLATES
        .iter()
        .find(|t| t.0 == q.template)
        .ok_or(format!("unknown template {}", q.template))?;
    let r = q.rate_pct / 100.0;
    let flat = q.iv_pct / 100.0;
    let listed: Vec<Listed> = if q.strikes.is_empty() {
        let n = 400i64;
        let mid = (q.forward / q.strike_step).round() as i64;
        (mid - n..=mid + n)
            .filter(|&i| i > 0)
            .map(|i| Listed {
                strike: i as f64 * q.strike_step,
                ..Default::default()
            })
            .collect()
    } else {
        q.strikes.iter().copied().filter(|l| ok(l.strike)).collect()
    };
    let nearest = |target: f64| {
        listed.iter().min_by(|a, b| {
            (a.strike - target)
                .abs()
                .total_cmp(&(b.strike - target).abs())
        })
    };
    let iv = |l: &Listed, k: OptionType| {
        match k {
            OptionType::Call => l.call_iv,
            OptionType::Put => l.put_iv,
        }
        .filter(|&v| ok(v))
        .unwrap_or(flat)
    };
    let price = |l: &Listed, k: OptionType, days: f64| {
        let quoted = match k {
            OptionType::Call => l.call,
            OptionType::Put => l.put,
        };
        quoted
            .filter(|&v| ok(v) && days == q.days)
            .unwrap_or_else(|| {
                let t = (days / 365.0).max(1e-6);
                let f = q.forward * carry(days, q.days, r);
                black76(k, f, l.strike, t, r, iv(l, k)).price
            })
    };
    let atm = nearest(q.forward).ok_or("the chain has no strikes")?.strike;
    // The strike one step out on a side, by the rule.
    let first = |k: OptionType| -> f64 {
        let side = if k == OptionType::Call { 1.0 } else { -1.0 };
        let otm = listed
            .iter()
            .filter(|l| (l.strike - q.forward) * side > 0.0);
        let by = |score: &dyn Fn(&Listed) -> f64| {
            otm.clone()
                .min_by(|a, b| score(a).total_cmp(&score(b)))
                .map_or(atm + side * q.width, |l| l.strike)
        };
        match q.pick {
            Pick::Offset => atm + side * q.width,
            Pick::Delta(d) => by(&|l| {
                let t = (q.days / 365.0).max(1e-6);
                let g = black76(k, q.forward, l.strike, t, r, iv(l, k));
                (g.delta.abs() - d).abs()
            }),
            Pick::Premium(p) => by(&|l| (price(l, k, q.days) - p).abs()),
        }
    };
    shape
        .iter()
        .map(|&(kind, k, lots, far)| {
            let days = if far {
                q.far_days.max(q.days + 1.0)
            } else {
                q.days
            };
            let Some(option) = kind.option() else {
                return Ok(PlanLeg {
                    kind,
                    strike: 0.0,
                    qty: lots * q.lot,
                    entry_price: q.forward,
                    iv: 0.0,
                    days: 0.0,
                });
            };
            let target = if k == 0.0 {
                atm
            } else if k.abs() >= 1.0 && (k > 0.0) == (option == OptionType::Call) {
                first(option) + (k - k.signum()) * q.width
            } else {
                atm + k * q.width
            };
            let l = nearest(target).ok_or("the chain has no strikes")?;
            Ok(PlanLeg {
                kind,
                strike: l.strike,
                qty: lots * q.lot,
                entry_price: price(l, option, days),
                iv: iv(l, option),
                days,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str, pick: Pick) -> Vec<PlanLeg> {
        build_template(&TemplateRequest {
            template: name.into(),
            forward: 24_010.0,
            days: 30.0,
            far_days: 60.0,
            iv_pct: 15.0,
            rate_pct: 6.5,
            lot: 75.0,
            width: 500.0,
            strike_step: 50.0,
            pick,
            strikes: vec![],
        })
        .unwrap()
    }

    fn request(legs: Vec<PlanLeg>) -> PlanRequest {
        PlanRequest {
            legs,
            forward: 24_010.0,
            rate_pct: 6.5,
            iv_shift_pct: 0.0,
            ahead: 0.0,
            lo: None,
            hi: None,
            points: 161,
            grid_rows: 9,
            grid_cols: 6,
        }
    }

    #[test]
    fn matches_the_single_expiry_engine() {
        // The older engine is checked against hand figures; this one must agree.
        for (name, _, shape) in TEMPLATES {
            if shape.iter().any(|l| l.3 || l.0 == F) {
                continue;
            }
            let legs = template(name, Pick::Offset);
            let old = crate::Plan {
                legs: legs
                    .iter()
                    .map(|l| crate::Leg {
                        kind: l.kind.option().unwrap(),
                        strike: l.strike,
                        qty: l.qty,
                        entry_price: l.entry_price,
                        iv: l.iv,
                    })
                    .collect(),
            };
            let (a, e) = (analyze_plan(&request(legs)).unwrap(), old.expiry());
            assert!(a.exact, "{name}");
            let same = |x: Option<f64>, y: Option<f64>| match (x, y) {
                (Some(x), Some(y)) => (x - y).abs() < 1e-6,
                (None, None) => true,
                _ => false,
            };
            assert!(same(a.max_profit, e.max_profit), "{name}");
            assert!(same(a.max_loss, e.max_loss), "{name}");
            assert_eq!(a.breakevens.len(), e.breakevens.len(), "{name}");
            for (x, y) in a.breakevens.iter().zip(&e.breakevens) {
                assert!((x - y).abs() < 1e-6, "{name}: {x} {y}");
            }
            // Entered at the model's own prices, a plan is worth nothing yet.
            assert!(a.now.price.abs() < 1e-6, "{name}: {}", a.now.price);
        }
    }

    #[test]
    fn stock_and_calendar_plans() {
        let a = analyze_plan(&request(template("covered_call", Pick::Offset))).unwrap();
        let call = &template("covered_call", Pick::Offset)[1];
        assert!(a.exact && a.max_loss.is_some());
        let best = 75.0 * (24_500.0 - 24_010.0 + call.entry_price);
        assert!((a.max_profit.unwrap() - best).abs() < 1e-6);
        assert!((a.breakevens[0] - (24_010.0 - call.entry_price)).abs() < 1e-6);

        let a = analyze_plan(&request(template("call_calendar", Pick::Offset))).unwrap();
        assert!(!a.exact && a.horizon == 30.0);
        assert_eq!(a.breakevens.len(), 2, "{:?}", a.breakevens);
        // Best near the strike; the most it can lose is about the debit.
        assert!(a.breakevens[0] < 24_000.0 && a.breakevens[1] > 24_000.0);
        assert!(a.max_loss.unwrap() >= a.net_credit - 0.02 * a.net_credit.abs());
        assert!(a.max_loss.unwrap() < 0.0 && a.max_profit.unwrap() > 0.0);
    }

    #[test]
    fn probability_of_profit_matches_simulation() {
        let a = analyze_plan(&request(template("iron_condor", Pick::Offset))).unwrap();
        let end = |x: f64| net(&template("iron_condor", Pick::Offset), x, 1e9, 0.065, 0.0).price;
        // Evenly spaced quantiles of the same lognormal, by bisection on the CDF.
        let n = 4000;
        let s = a.expected_move;
        let wins = (0..n)
            .filter(|i| {
                let u = (*i as f64 + 0.5) / n as f64;
                let (mut lo, mut hi) = (-8.0, 8.0);
                for _ in 0..60 {
                    let m = 0.5 * (lo + hi);
                    if norm_cdf(m) < u { lo = m } else { hi = m }
                }
                end(24_010.0 * (s * lo - 0.5 * s * s).exp()) > 0.0
            })
            .count();
        let p = a.profit_probability.unwrap();
        assert!((p - wins as f64 / n as f64).abs() < 1e-3, "{p}");
    }

    #[test]
    fn strikes_by_delta_and_premium() {
        let legs = template("short_strangle", Pick::Delta(0.16));
        for l in &legs {
            let g = black76(
                l.kind.option().unwrap(),
                24_010.0,
                l.strike,
                30.0 / 365.0,
                0.065,
                0.15,
            );
            assert!((g.delta.abs() - 0.16).abs() < 0.01, "{}", g.delta);
        }
        let legs = template("iron_condor", Pick::Premium(100.0));
        assert!(
            legs[1..3]
                .iter()
                .all(|l| (l.entry_price - 100.0).abs() < 8.0)
        );
        assert_eq!(legs[1].strike - legs[0].strike, 500.0);
        assert_eq!(legs[3].strike - legs[2].strike, 500.0);
    }

    #[test]
    fn greek_curves_match_finite_differences() {
        let q = request(template("call_ratio", Pick::Offset));
        let a = analyze_plan(&q).unwrap();
        let h = 1.0;
        let f = |x: f64, d: f64, s: f64| net(&q.legs, x, d, 0.065, s).price;
        let x = a.xs[80];
        let delta = (f(x + h, 0.0, 0.0) - f(x - h, 0.0, 0.0)) / (2.0 * h);
        assert!((a.delta[80] - delta).abs() < 1e-3 * delta.abs().max(1.0));
        let theta = (f(x, 0.01, 0.0) - f(x, -0.01, 0.0)) / 0.02;
        assert!((a.theta[80] - theta).abs() < 1e-2 * theta.abs().max(1.0));
        let vega = (f(x, 0.0, 1e-4) - f(x, 0.0, -1e-4)) / 0.02;
        assert!((a.vega[80] - vega).abs() < 1e-3 * vega.abs().max(1.0));
        // The grid's last column is expiry.
        assert_eq!((a.grid.len(), a.grid[0].len()), (9, 6));
        let mid = 0.5 * (a.grid_prices[3] + a.grid_prices[4]);
        assert!((a.grid[3][5] - net(&q.legs, mid, 1e9, 0.065, 0.0).price).abs() < 1e-9);
    }

    #[test]
    fn bad_plans_are_errors() {
        assert!(analyze_plan(&request(vec![])).is_err());
        let mut legs = template("long_straddle", Pick::Offset);
        legs[0].strike = f64::NAN;
        assert!(analyze_plan(&request(legs)).is_err());
    }
}
