//! Parity tests: every indicator against an independent, straight-from-the-definition
//! reference (recomputed from scratch per bar where the definition allows), and live
//! tick-by-tick replay against the batch run (no repainting).

// References index several columns in step, as the textbook formulas do.
#![allow(clippy::needless_range_loop)]

use crate::{Bar, Columns, Live, batch, catalog, create, def};
use speedycharts_model::{Bars, synthetic};

const TOL: f64 = 1e-9;

fn close_enough(a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    (a - b).abs() <= TOL * a.abs().max(b.abs()).max(1.0)
}

fn assert_columns(name: &str, got: &Columns, want: &Columns) {
    assert_eq!(got.len(), want.len(), "{name}: output count");
    for (o, (g, w)) in got.iter().zip(want).enumerate() {
        assert_eq!(g.len(), w.len(), "{name}[{o}]: length");
        for i in 0..g.len() {
            assert!(
                close_enough(g[i], w[i]),
                "{name}[{o}] at bar {i}: got {}, want {}",
                g[i],
                w[i]
            );
        }
    }
}

/// Daily bars with a few flat stretches (equal highs and lows, unchanged closes) to
/// hit the edge cases.
fn sample() -> Bars {
    let mut b = synthetic::daily(3000, 500.0, 11);
    for i in 1000..1030 {
        let c = b.close[999];
        b.open[i] = c;
        b.high[i] = c;
        b.low[i] = c;
        b.close[i] = c;
    }
    b
}

// ---- References: plain loops over the columns, written from the definitions. ----

fn nan(n: usize) -> Vec<f64> {
    vec![f64::NAN; n]
}

fn ref_sma(x: &[f64], p: usize) -> Vec<f64> {
    // Starts at the first non-NaN input, like the chained averages.
    let start = x.iter().position(|v| !v.is_nan()).unwrap_or(x.len());
    let mut out = nan(x.len());
    for i in start + p - 1..x.len() {
        out[i] = x[i + 1 - p..=i].iter().sum::<f64>() / p as f64;
    }
    out
}

fn ref_smooth(x: &[f64], p: usize, alpha: f64) -> Vec<f64> {
    let start = x.iter().position(|v| !v.is_nan()).unwrap_or(x.len());
    let mut out = nan(x.len());
    if start + p > x.len() {
        return out;
    }
    let mut v = x[start..start + p].iter().sum::<f64>() / p as f64;
    out[start + p - 1] = v;
    for i in start + p..x.len() {
        v = alpha * x[i] + (1.0 - alpha) * v;
        out[i] = v;
    }
    out
}

fn ref_ema(x: &[f64], p: usize) -> Vec<f64> {
    ref_smooth(x, p, 2.0 / (p as f64 + 1.0))
}

fn ref_rma(x: &[f64], p: usize) -> Vec<f64> {
    ref_smooth(x, p, 1.0 / p as f64)
}

fn ref_wma(x: &[f64], p: usize) -> Vec<f64> {
    let mut out = nan(x.len());
    let denom = (p * (p + 1)) as f64 / 2.0;
    for i in p - 1..x.len() {
        out[i] = (0..p)
            .map(|j| (j + 1) as f64 * x[i + 1 - p + j])
            .sum::<f64>()
            / denom;
    }
    out
}

fn ref_tr(b: &Bars) -> Vec<f64> {
    let mut tr = nan(b.len());
    for i in 1..b.len() {
        let pc = b.close[i - 1];
        tr[i] = (b.high[i] - b.low[i])
            .max((b.high[i] - pc).abs())
            .max((b.low[i] - pc).abs());
    }
    tr
}

fn ref_atr(b: &Bars, p: usize) -> Vec<f64> {
    ref_rma(&ref_tr(b), p)
}

fn ref_rsi(c: &[f64], p: usize) -> Vec<f64> {
    let mut gains = nan(c.len());
    let mut losses = nan(c.len());
    for i in 1..c.len() {
        let d = c[i] - c[i - 1];
        gains[i] = d.max(0.0);
        losses[i] = (-d).max(0.0);
    }
    let (g, l) = (ref_rma(&gains, p), ref_rma(&losses, p));
    g.iter()
        .zip(&l)
        .map(|(&g, &l)| {
            if g.is_nan() {
                f64::NAN
            } else if l == 0.0 {
                if g == 0.0 { 50.0 } else { 100.0 }
            } else {
                100.0 - 100.0 / (1.0 + g / l)
            }
        })
        .collect()
}

fn ref_extreme(x: &[f64], p: usize, hi: bool) -> Vec<f64> {
    let mut out = nan(x.len());
    for i in p - 1..x.len() {
        let w = x[i + 1 - p..=i].iter().copied();
        out[i] = if hi {
            w.fold(f64::MIN, f64::max)
        } else {
            w.fold(f64::MAX, f64::min)
        };
    }
    out
}

fn reference(id: &str, b: &Bars, p: &[f64]) -> Columns {
    let n = b.len();
    let c = &b.close;
    let pi = |i: usize| p[i] as usize;
    match id {
        "sma" => vec![ref_sma(c, pi(0))],
        "ema" => vec![ref_ema(c, pi(0))],
        "wma" => vec![ref_wma(c, pi(0))],
        "volume_ma" => vec![ref_sma(&b.volume, pi(0))],
        "bollinger" => {
            let (per, k) = (pi(0), p[1]);
            let mid = ref_sma(c, per);
            let mut up = nan(n);
            let mut lo = nan(n);
            for i in per - 1..n {
                let m = mid[i];
                let var = c[i + 1 - per..=i]
                    .iter()
                    .map(|x| (x - m).powi(2))
                    .sum::<f64>()
                    / per as f64;
                up[i] = m + k * var.sqrt();
                lo[i] = m - k * var.sqrt();
            }
            vec![mid, up, lo]
        }
        "donchian" => {
            let hi = ref_extreme(&b.high, pi(0), true);
            let lo = ref_extreme(&b.low, pi(0), false);
            let mid = hi.iter().zip(&lo).map(|(h, l)| (h + l) / 2.0).collect();
            vec![hi, lo, mid]
        }
        "keltner" => {
            let mid = ref_ema(c, pi(0));
            let atr = ref_atr(b, pi(2));
            let both = |f: &dyn Fn(f64, f64) -> f64| -> Vec<f64> {
                mid.iter()
                    .zip(&atr)
                    .map(|(&m, &a)| {
                        if m.is_nan() || a.is_nan() {
                            f64::NAN
                        } else {
                            f(m, a)
                        }
                    })
                    .collect()
            };
            vec![
                both(&|m, _| m),
                both(&|m, a| m + p[1] * a),
                both(&|m, a| m - p[1] * a),
            ]
        }
        "vwap" => {
            let off = (p[0] * 3600.0).round() as i64;
            let mut out = nan(n);
            for i in 0..n {
                let day = (b.time[i] + off).div_euclid(86_400);
                let mut j = i;
                while j > 0 && (b.time[j - 1] + off).div_euclid(86_400) == day {
                    j -= 1;
                }
                let tp = |k: usize| (b.high[k] + b.low[k] + b.close[k]) / 3.0;
                let (pv, v) = (j..=i).fold((0.0, 0.0), |(pv, v), k| {
                    (pv + tp(k) * b.volume[k], v + b.volume[k])
                });
                out[i] = if v > 0.0 { pv / v } else { tp(i) };
            }
            vec![out]
        }
        "supertrend" => {
            let atr = ref_atr(b, pi(0));
            let m = p[1];
            let (mut up_line, mut down_line) = (nan(n), nan(n));
            let (mut fu, mut fl, mut up) = (f64::NAN, f64::NAN, true);
            let mut started = false;
            for i in 0..n {
                if atr[i].is_nan() {
                    continue;
                }
                let hl2 = (b.high[i] + b.low[i]) / 2.0;
                let (bu, bl) = (hl2 + m * atr[i], hl2 - m * atr[i]);
                if !started {
                    started = true;
                    fu = bu;
                    fl = bl;
                    up = c[i] >= hl2;
                } else {
                    let pc = c[i - 1];
                    let nfu = if bu < fu || pc > fu { bu } else { fu };
                    let nfl = if bl > fl || pc < fl { bl } else { fl };
                    up = if up { c[i] >= nfl } else { c[i] > nfu };
                    fu = nfu;
                    fl = nfl;
                }
                if up {
                    up_line[i] = fl;
                } else {
                    down_line[i] = fu;
                }
            }
            vec![up_line, down_line]
        }
        "rsi" => vec![ref_rsi(c, pi(0))],
        "macd" => {
            let f = ref_ema(c, pi(0));
            let s = ref_ema(c, pi(1));
            let m: Vec<f64> = f.iter().zip(&s).map(|(a, b)| a - b).collect();
            let sig = ref_ema(&m, pi(2));
            let hist = m.iter().zip(&sig).map(|(a, b)| a - b).collect();
            let line = m
                .iter()
                .zip(&sig)
                .map(|(&a, b)| if b.is_nan() { f64::NAN } else { a })
                .collect();
            vec![hist, line, sig]
        }
        "stochastic" => {
            let hh = ref_extreme(&b.high, pi(0), true);
            let ll = ref_extreme(&b.low, pi(0), false);
            let raw: Vec<f64> = (0..n)
                .map(|i| {
                    if hh[i].is_nan() {
                        f64::NAN
                    } else if hh[i] > ll[i] {
                        100.0 * (c[i] - ll[i]) / (hh[i] - ll[i])
                    } else {
                        50.0
                    }
                })
                .collect();
            let k = ref_sma(&raw, pi(1));
            let d = ref_sma(&k, pi(2));
            vec![k, d]
        }
        "atr" => vec![ref_atr(b, pi(0))],
        "adx" => {
            let per = pi(0);
            let (mut pdm, mut mdm) = (nan(n), nan(n));
            for i in 1..n {
                let up = b.high[i] - b.high[i - 1];
                let down = b.low[i - 1] - b.low[i];
                pdm[i] = if up > down && up > 0.0 { up } else { 0.0 };
                mdm[i] = if down > up && down > 0.0 { down } else { 0.0 };
            }
            let tr = ref_rma(&ref_tr(b), per);
            let (sp, sm) = (ref_rma(&pdm, per), ref_rma(&mdm, per));
            let pdi: Vec<f64> = (0..n)
                .map(|i| {
                    if tr[i] > 0.0 {
                        100.0 * sp[i] / tr[i]
                    } else if tr[i].is_nan() {
                        f64::NAN
                    } else {
                        0.0
                    }
                })
                .collect();
            let mdi: Vec<f64> = (0..n)
                .map(|i| {
                    if tr[i] > 0.0 {
                        100.0 * sm[i] / tr[i]
                    } else if tr[i].is_nan() {
                        f64::NAN
                    } else {
                        0.0
                    }
                })
                .collect();
            let dx: Vec<f64> = (0..n)
                .map(|i| {
                    if pdi[i].is_nan() {
                        f64::NAN
                    } else if pdi[i] + mdi[i] > 0.0 {
                        100.0 * (pdi[i] - mdi[i]).abs() / (pdi[i] + mdi[i])
                    } else {
                        0.0
                    }
                })
                .collect();
            vec![ref_rma(&dx, per), pdi, mdi]
        }
        "obv" => {
            let mut out = vec![0.0; n];
            for i in 1..n {
                out[i] = out[i - 1]
                    + if c[i] > c[i - 1] {
                        b.volume[i]
                    } else if c[i] < c[i - 1] {
                        -b.volume[i]
                    } else {
                        0.0
                    };
            }
            vec![out]
        }
        "regime" => {
            let adx = &reference("adx", b, &p[2..3])[0];
            let (f, s) = (ref_ema(c, p[0] as usize), ref_ema(c, p[1] as usize));
            let mut out = vec![nan(n); 3];
            for i in 0..n {
                if f[i].is_nan() || s[i].is_nan() || adx[i].is_nan() {
                    continue;
                }
                let trend = adx[i] >= p[3];
                let state = match trend {
                    true if f[i] > s[i] => 0,
                    true if f[i] < s[i] => 1,
                    _ => 2,
                };
                out[state][i] = 1.0;
            }
            out
        }
        other => panic!("no reference for {other}"),
    }
}

fn defaults(id: &str) -> Vec<f64> {
    def(id).unwrap().params.iter().map(|p| p.default).collect()
}

/// Several parameter sets per indicator: defaults, and short and long periods.
fn param_sets(id: &str) -> Vec<Vec<f64>> {
    let d = defaults(id);
    let mut sets = vec![d.clone()];
    let pdefs = def(id).unwrap().params;
    if !pdefs.is_empty() {
        let scaled = |f: f64| {
            d.iter()
                .zip(pdefs)
                .map(|(v, p)| {
                    if p.integer {
                        (v * f).round().max(1.0)
                    } else {
                        *v
                    }
                })
                .collect::<Vec<_>>()
        };
        sets.push(scaled(0.25));
        sets.push(scaled(5.0));
    }
    sets
}

#[test]
fn batch_matches_reference() {
    let daily = sample();
    let intraday = synthetic::intraday_minutes(375 * 8, 800.0, 5);
    // Those written as formulas are checked against pandas instead, by
    // scripts/check_indicators.py, whose answers `golden_values_hold` keeps.
    for d in crate::FIRST {
        let bars = if d.id == "vwap" { &intraday } else { &daily };
        for p in param_sets(d.id) {
            let got = batch(create(d.id, &p).unwrap(), bars);
            let want = reference(d.id, bars, &p);
            assert_columns(&format!("{} {p:?}", d.id), &got, &want);
        }
    }
}

#[test]
fn warmup_is_the_first_valid_bar() {
    let bars = sample();
    for d in catalog() {
        for p in param_sets(d.id) {
            let ind = create(d.id, &p).unwrap();
            let w = ind.warmup();
            let cols = batch(ind, &bars);
            // The first bar where any output is valid.
            let first = (0..bars.len())
                .find(|&i| cols.iter().any(|c| !c[i].is_nan()))
                .unwrap();
            if d.id == "pivots" {
                assert!(first >= w); // after the first day, week or month
            } else if d.formula.is_empty() {
                assert_eq!(first, w, "{} {p:?}", d.id);
            } else {
                // A formula only knows when it can start.
                assert!(first >= w, "{} {p:?}: {first} {w}", d.id);
            }
        }
    }
}

/// Ticks of a forming bar: it opens flat, wanders, then reaches its final values.
fn ticks(b: &Bar) -> [Bar; 3] {
    let mid = (b.open + b.close) / 2.0;
    let wander = b.open + (b.high - b.low) * 0.37;
    [
        Bar {
            high: b.open,
            low: b.open,
            close: b.open,
            volume: b.volume * 0.1,
            ..*b
        },
        Bar {
            high: b.open.max(wander).max(mid),
            low: b.open.min(wander).min(mid),
            close: wander,
            volume: b.volume * 0.6,
            ..*b
        },
        *b,
    ]
}

#[test]
fn live_ticks_never_repaint_closed_bars() {
    let daily = synthetic::daily(600, 500.0, 12);
    let intraday = synthetic::intraday_minutes(375 * 3, 800.0, 6);
    for d in catalog() {
        let bars = if d.id == "vwap" { &intraday } else { &daily };
        let p = defaults(d.id);
        let mut live = Live::new(create(d.id, &p).unwrap());
        // Value of each bar as it closed, captured the moment the next bar opened.
        let mut at_close: Columns = vec![Vec::new(); live.columns().len()];
        for i in 0..bars.len() {
            let [a, b, c] = ticks(&Bar::of(bars, i));
            live.push(&a);
            if i > 0 {
                for (o, col) in live.columns().iter().enumerate() {
                    at_close[o].push(col[i - 1]);
                }
            }
            live.revise_last(&b);
            live.revise_last(&c);
        }
        for (o, col) in live.columns().iter().enumerate() {
            at_close[o].push(col[bars.len() - 1]);
        }
        let want = batch(create(d.id, &p).unwrap(), bars);
        // Live equals batch exactly: the same code on the same final bars.
        for (o, (g, w)) in live.columns().iter().zip(&want).enumerate() {
            for i in 0..g.len() {
                assert!(
                    g[i].to_bits() == w[i].to_bits() || (g[i].is_nan() && w[i].is_nan()),
                    "{}[{o}] bar {i}: live {} batch {}",
                    d.id,
                    g[i],
                    w[i]
                );
            }
        }
        // And nothing changed after a bar closed.
        assert_columns(&format!("{} closed", d.id), &at_close, live.columns());
    }
}

#[test]
fn long_history_stays_within_tolerance() {
    // Running sums are resynchronised, so 200k bars still match the reference.
    let bars = synthetic::daily(200_000, 1000.0, 3);
    for id in ["sma", "wma", "volume_ma"] {
        let p = [50.0];
        assert_columns(
            id,
            &batch(create(id, &p).unwrap(), &bars),
            &reference(id, &bars, &p),
        );
    }
}

#[test]
fn create_rejects_unknown_and_clamps() {
    assert!(create("nope", &[]).is_err());
    // Period 0 is clamped to 1: SMA(1) is the close itself.
    let bars = synthetic::daily(10, 100.0, 1);
    let cols = batch(create("sma", &[0.0]).unwrap(), &bars);
    assert_eq!(cols[0], bars.close);
}

#[test]
fn live_from_history_matches_batch_and_continues() {
    let bars = synthetic::daily(800, 250.0, 31);
    let mut head = bars.clone();
    head.truncate(500);
    for def in crate::catalog() {
        let make = || crate::create(def.id, &[]).unwrap();
        let full = crate::batch(make(), &bars);
        let mut live = Live::with_history(make(), &head);
        assert_eq!(live.len(), 500);
        // The last history bar was forming: revise it with its final values, then go on.
        live.revise_last(&Bar::of(&bars, 499));
        for i in 500..bars.len() {
            live.push(&Bar::of(&bars, i));
        }
        for (o, col) in full.iter().enumerate() {
            for (i, (&a, &b)) in col.iter().zip(&live.columns()[o]).enumerate() {
                assert!(
                    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
                    "{} output {o} bar {i}: {a} vs {b}",
                    def.id
                );
            }
        }
    }
}

#[test]
fn an_indicator_on_another_matches_its_definition() {
    use crate::indicators::On;
    let bars = sample();
    let make = || {
        Box::new(On::new(
            create("macd", &[]).unwrap(),
            2,
            create("ema", &[9.0]).unwrap(),
        ))
    };
    let signal = &reference("macd", &bars, &defaults("macd"))[2];
    let want = vec![ref_ema(signal, 9)];
    assert_columns("ema of macd signal", &batch(make(), &bars), &want);
    // Live, with ticks on every bar, gives the same.
    let mut live = Live::new(make());
    for i in 0..600 {
        let [a, b, c] = ticks(&Bar::of(&bars, i));
        live.push(&a);
        live.revise_last(&b);
        live.revise_last(&c);
    }
    let head = vec![want[0][..600].to_vec()];
    assert_columns("live", live.columns(), &head);
}

#[test]
fn golden_values_hold() {
    let bars = synthetic::daily(1500, 100.0, 11);
    let mut lines = include_str!("golden.txt").lines().skip(1);
    for d in catalog() {
        let cols = batch(create(d.id, &[]).unwrap(), &bars);
        let mut want = lines.next().unwrap().split(' ');
        assert_eq!(want.next(), Some(d.id));
        for (c, w) in cols.iter().zip(want) {
            let v = c[bars.len() - 1];
            match w.parse::<f64>() {
                Ok(w) => assert!((v - w).abs() <= 1e-9 * w.abs().max(1.0), "{} {v} {w}", d.id),
                Err(_) => assert!(v.is_nan(), "{} {v}", d.id),
            }
        }
    }
    for k in crate::patterns::KINDS {
        let p = crate::patterns::Pattern::new(k.id).unwrap();
        let c = &batch(Box::new(p), &bars)[0];
        let count = |f: fn(&f64) -> bool| c.iter().copied().filter(f).count();
        let got = format!("{} {} {}", k.id, count(|&v| v > 0.0), count(|&v| v < 0.0));
        assert_eq!(lines.next(), Some(got.as_str()));
    }
}

/// TA-Lib asks nothing of the size of the fifth candle.
#[test]
fn a_mat_hold_may_end_with_a_modest_candle() {
    let mut bars = Bars::default();
    let last = [(100, 140), (146, 141), (139, 134), (133, 127), (138, 149)];
    for (i, (o, c)) in [(100, 110); 10].into_iter().chain(last).enumerate() {
        let (o, c) = (f64::from(o), f64::from(c));
        bars.time.push(i as i64 * 86_400);
        bars.open.push(o);
        bars.high.push(o.max(c));
        bars.low.push(o.min(c));
        bars.close.push(c);
        bars.volume.push(1.0);
    }
    let p = crate::patterns::Pattern::new("cdlmathold").unwrap();
    assert_eq!(batch(Box::new(p), &bars)[0][14], 100.0);
}
