//! Distributions, relationships and grids.

use crate::axes::{Area, Dom, Frame, extent, frame, head, named, nice, scale_key};
use crate::business::{dots, x_text};
use crate::radial::wedge;
use crate::scene::{Align, Color, Point, Scene, fit};
use crate::spec::{Kind, Res, Spec, civil, fmt, month_name, unique};
use speedycharts_model::time::days_from_civil;
use std::f64::consts::TAU;

pub fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// Sample standard deviation.
pub fn deviation(v: &[f64]) -> f64 {
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len().max(2) - 1) as f64).sqrt()
}

/// Of sorted values, between neighbours (as spreadsheets and NumPy do).
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    let at = q * (sorted.len() - 1) as f64;
    let i = at as usize;
    let next = sorted[(i + 1).min(sorted.len() - 1)];
    sorted[i] + (next - sorted[i]) * (at - i as f64)
}

pub fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let p: Vec<(f64, f64)> = a
        .iter()
        .copied()
        .zip(b.iter().copied())
        .filter(|p| p.0.is_finite() && p.1.is_finite())
        .collect();
    let n = p.len() as f64;
    let (ma, mb) = (
        p.iter().map(|p| p.0).sum::<f64>() / n,
        p.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in p {
        ab += (x - ma) * (y - mb);
        aa += (x - ma).powi(2);
        bb += (y - mb).powi(2);
    }
    ab / (aa * bb).sqrt()
}

/// Slope and intercept of the least-squares line.
fn fitted(p: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = p.len() as f64;
    let (mx, my) = (
        p.iter().map(|p| p.0).sum::<f64>() / n,
        p.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let xx: f64 = p.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let k = p.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>() / xx;
    (p.len() > 1 && xx > 0.0).then_some((k, my - k * mx))
}

/// Density at `at`, with Silverman's bandwidth.
pub fn density_at(v: &[f64], at: &[f64]) -> Vec<f64> {
    let h = bandwidth(v);
    let k = 1.0 / (v.len() as f64 * h * TAU.sqrt());
    at.iter()
        .map(|x| {
            v.iter()
                .map(|y| (-((x - y) / h).powi(2) / 2.0).exp())
                .sum::<f64>()
                * k
        })
        .collect()
}

fn bandwidth(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let iqr = (quantile(&s, 0.75) - quantile(&s, 0.25)) / 1.34;
    let sd = deviation(v);
    let spread = if iqr > 0.0 { sd.min(iqr) } else { sd };
    if spread > 0.0 {
        0.9 * spread * (v.len() as f64).powf(-0.2)
    } else {
        1.0
    }
}

/// Named groups of values: by `series` (or `x`), else one group per column.
fn groups(s: &Spec) -> Res<Vec<(String, Vec<f64>)>> {
    let by = s
        .str("series")
        .or(s.str("x"))
        .filter(|c| s.t.kind(c) == Kind::Text);
    let by = by.map(String::from).or_else(|| {
        if s.list("y").len() > 1 {
            None
        } else {
            s.t.names
                .iter()
                .find(|n| s.t.kind(n) == Kind::Text)
                .cloned()
        }
    });
    let mut out: Vec<(String, Vec<f64>)> = Vec::new();
    if let Some(by) = by {
        let (g, v) = (s.t.text(&by)?, s.t.num(&s.value()?)?);
        out = unique(&g).into_iter().map(|n| (n, Vec::new())).collect();
        for (g, v) in g.iter().zip(v) {
            if let Some(o) = out.iter_mut().find(|o| o.0 == *g) {
                o.1.push(v);
            }
        }
    } else {
        let given = s.list("y");
        let cols = if given.is_empty() {
            s.t.names
                .iter()
                .filter(|n| s.t.kind(n) == Kind::Number)
                .cloned()
                .collect()
        } else {
            given
        };
        for c in cols {
            let v = s.t.num(&c)?;
            out.push((c, v));
        }
    }
    for o in &mut out {
        o.1.retain(|v| v.is_finite());
        o.1.sort_by(f64::total_cmp);
    }
    out.retain(|o| !o.1.is_empty());
    if out.is_empty() {
        Err("there are no numbers to describe".into())
    } else {
        Ok(out)
    }
}

fn names_of(g: &[(String, Vec<f64>)]) -> Vec<String> {
    g.iter().map(|g| g.0.clone()).collect()
}

/// Edges of about `n` equal bins on round numbers.
pub fn bins(lo: f64, hi: f64, n: f64) -> Vec<f64> {
    let step = nice((hi - lo).max(1e-12) / n);
    let first = (lo / step + 1e-9).floor();
    let count = ((hi / step - first) + 1e-9).floor() as usize + 1;
    (0..=count).map(|i| (first + i as f64) * step).collect()
}

pub fn histogram(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let (lo, hi) = extent(g.iter().flat_map(|g| g.1.iter().copied())).unwrap_or((0.0, 1.0));
    let most = g.iter().map(|g| g.1.len()).max().unwrap_or(1) as f64;
    let edges = bins(
        lo,
        hi,
        s.num("bins", (most.log2() + 1.0).max(most.cbrt() * 1.5) * 1.8)
            .clamp(1.0, 200.0),
    );
    let step = edges[1] - edges[0];
    let counts: Vec<Vec<f64>> = g
        .iter()
        .map(|g| {
            let mut c = vec![0.0; edges.len() - 1];
            let last = c.len() - 1;
            g.1.iter()
                .for_each(|v| c[(((v - edges[0]) / step + 1e-9) as usize).min(last)] += 1.0);
            c
        })
        .collect();
    let names = names_of(&g);
    let room = head(sc, s, &named(s, &names));
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(edges[0], edges[edges.len() - 1]),
        Dom::around(counts.concat(), true),
    );
    let clear = if g.len() > 1 { 0.55 } else { 0.9 };
    for (k, c) in counts.iter().enumerate() {
        for (i, n) in c.iter().enumerate().filter(|c| *c.1 > 0.0) {
            let (p, q) = (f.at(edges[i], 0.0), f.at(edges[i + 1], *n));
            sc.rect(
                (p.0 + 0.5, p.1),
                (q.0 - 0.5, q.1),
                s.color(k).alpha(clear),
                format!(
                    "{}\n{} to {}: {}",
                    names[k],
                    fmt(edges[i]),
                    fmt(edges[i + 1]),
                    fmt(*n)
                ),
            );
        }
    }
    Ok(())
}

fn curve_range(g: &[(String, Vec<f64>)]) -> Vec<f64> {
    let (lo, hi) = extent(g.iter().flat_map(|g| {
        let h = bandwidth(&g.1) * 2.5;
        [g.1[0] - h, g.1[g.1.len() - 1] + h]
    }))
    .unwrap_or((0.0, 1.0));
    (0..=160)
        .map(|i| lo + (hi - lo) * i as f64 / 160.0)
        .collect()
}

pub fn density(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let xs = curve_range(&g);
    let d: Vec<Vec<f64>> = g.iter().map(|g| density_at(&g.1, &xs)).collect();
    let names = names_of(&g);
    let room = head(sc, s, &named(s, &names));
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(xs[0], xs[160]),
        Dom::around(d.concat(), true),
    );
    for (k, d) in d.iter().enumerate() {
        let mut p: Vec<Point> = xs.iter().zip(d).map(|(x, y)| f.at(*x, *y)).collect();
        sc.line(&p, s.color(k), 2.0);
        p.extend([f.at(xs[160], 0.0), f.at(xs[0], 0.0)]);
        sc.poly(&p, s.color(k).alpha(0.2), names[k].clone());
    }
    Ok(())
}

pub fn ecdf(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let names = names_of(&g);
    let room = head(sc, s, &named(s, &names));
    let x = Dom::around(g.iter().flat_map(|g| g.1.iter().copied()), false);
    let f = frame(sc, s, room, x, Dom::Num(0.0, 1.0));
    for (k, (_, v)) in g.iter().enumerate() {
        let n = v.len() as f64;
        let p: Vec<Point> = v
            .iter()
            .enumerate()
            .flat_map(|(i, x)| [f.at(*x, i as f64 / n), f.at(*x, (i + 1) as f64 / n)])
            .collect();
        sc.line_tip(
            &p,
            s.color(k),
            2.0,
            format!("{}\nmedian {}", names[k], fmt(quantile(v, 0.5))),
        );
    }
    Ok(())
}

/// A value frame with one column per group, or one row when `horizontal`.
fn group_frame(s: &Spec, sc: &mut Scene, g: &[(String, Vec<f64>)], pad: f64) -> (Frame, bool) {
    let room = head(sc, s, &[]);
    let flat = s.flag("horizontal");
    let v = Dom::around(
        g.iter()
            .flat_map(|g| [g.1[0] - pad, g.1[g.1.len() - 1] + pad]),
        false,
    );
    let c = Dom::Band(names_of(g));
    (
        if flat {
            frame(sc, s, room, v, c)
        } else {
            frame(sc, s, room, c, v)
        },
        flat,
    )
}

fn turned(f: &Frame, flat: bool, c: usize, off: f64, v: f64) -> Point {
    if flat {
        (f.x.at(v), f.y.at(c as f64) + off)
    } else {
        (f.x.at(c as f64) + off, f.y.at(v))
    }
}

struct FiveNumbers {
    low: f64,
    q1: f64,
    mid: f64,
    q3: f64,
    high: f64,
}

/// Quartiles, and the last values within 1.5 box heights of the box.
fn five(v: &[f64]) -> FiveNumbers {
    let (q1, mid, q3) = (quantile(v, 0.25), quantile(v, 0.5), quantile(v, 0.75));
    let reach = 1.5 * (q3 - q1);
    let low = v.iter().copied().find(|x| *x >= q1 - reach).unwrap_or(q1);
    let high = v
        .iter()
        .rev()
        .copied()
        .find(|x| *x <= q3 + reach)
        .unwrap_or(q3);
    FiveNumbers {
        low,
        q1,
        mid,
        q3,
        high,
    }
}

fn draw_box(
    sc: &mut Scene,
    at: &dyn Fn(f64, f64) -> Point,
    half: f64,
    v: &[f64],
    c: Color,
    name: &str,
) {
    let b = five(v);
    let ink = sc.theme.text;
    sc.line(&[at(0.0, b.low), at(0.0, b.q1)], c, 1.5);
    sc.line(&[at(0.0, b.q3), at(0.0, b.high)], c, 1.5);
    for e in [b.low, b.high] {
        sc.line(&[at(-half * 0.5, e), at(half * 0.5, e)], c, 1.5);
    }
    let tip = format!(
        "{name} ({} values)\nmedian {}\nmiddle half {} to {}\nwhiskers {} to {}",
        v.len(),
        fmt(b.mid),
        fmt(b.q1),
        fmt(b.q3),
        fmt(b.low),
        fmt(b.high)
    );
    sc.shape(
        &[vec![
            at(-half, b.q1),
            at(half, b.q1),
            at(half, b.q3),
            at(-half, b.q3),
        ]],
        c.alpha(0.5),
        Some(c),
        tip,
    );
    sc.line(&[at(-half, b.mid), at(half, b.mid)], ink, 2.0);
}

pub fn boxplot(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let (f, flat) = group_frame(s, sc, &g, 0.0);
    let half = (if flat { f.y.band() } else { f.x.band() } * 0.3).min(40.0);
    for (k, (name, v)) in g.iter().enumerate() {
        let at = |off: f64, v: f64| turned(&f, flat, k, off, v);
        draw_box(sc, &at, half, v, s.color(k), name);
        let b = five(v);
        for x in v.iter().filter(|x| **x < b.low || **x > b.high).take(500) {
            sc.circle(at(0.0, *x), 2.5, s.color(k), format!("{name}: {}", fmt(*x)));
        }
    }
    Ok(())
}

pub fn violin(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let pad = g.iter().map(|g| bandwidth(&g.1) * 2.0).fold(0.0, f64::max);
    let (f, flat) = group_frame(s, sc, &g, pad);
    let half = (if flat { f.y.band() } else { f.x.band() } * 0.42).min(90.0);
    for (k, (name, v)) in g.iter().enumerate() {
        let xs = curve_range(&g[k..=k]);
        let d = density_at(v, &xs);
        let top = extent(d.iter().copied()).map_or(1.0, |e| e.1);
        let at = |off: f64, v: f64| turned(&f, flat, k, off, v);
        let mut p: Vec<Point> = xs
            .iter()
            .zip(&d)
            .map(|(x, d)| at(half * d / top, *x))
            .collect();
        p.extend(
            xs.iter()
                .zip(&d)
                .rev()
                .map(|(x, d)| at(-half * d / top, *x)),
        );
        sc.shape(&[p], s.color(k).alpha(0.3), Some(s.color(k)), None);
        draw_box(sc, &at, half * 0.1, v, s.color(k), name);
    }
    Ok(())
}

/// Each value as a dot, pushed aside until none overlap.
fn swarm(s: &Spec, sc: &mut Scene, jitter: bool) -> Res<()> {
    let g = groups(s)?;
    if g.iter().any(|g| g.1.len() > 3000) {
        return Err(
            "too many dots to place; use a violin or box plot for more than 3,000 values".into(),
        );
    }
    let (f, flat) = group_frame(s, sc, &g, 0.0);
    let half = if flat { f.y.band() } else { f.x.band() } * 0.42;
    for (k, (name, v)) in g.iter().enumerate() {
        let r = 3.5;
        let mut placed: Vec<Point> = Vec::new();
        for (i, x) in v.iter().enumerate() {
            let along = if flat { f.x.at(*x) } else { f.y.at(*x) };
            let off = if jitter {
                // The same every time: a fixed scatter, not a random one.
                ((i as f64 * 0.618_034).fract() - 0.5) * half
            } else {
                let near: Vec<Point> = placed
                    .iter()
                    .rev()
                    .take_while(|p| (p.0 - along).abs() < 2.0 * r)
                    .copied()
                    .collect();
                (0..200)
                    .map(|j| {
                        (j as f64 / 2.0).ceil() * r * 0.5 * if j % 2 == 0 { 1.0 } else { -1.0 }
                    })
                    .find(|o| {
                        near.iter()
                            .all(|p| (p.0 - along).powi(2) + (p.1 - o).powi(2) >= 4.0 * r * r)
                    })
                    .unwrap_or(half)
                    .clamp(-half, half)
            };
            placed.push((along, off));
            sc.circle(
                turned(&f, flat, k, off, *x),
                r,
                s.color(k).alpha(0.75),
                format!("{name}: {}", fmt(*x)),
            );
        }
    }
    Ok(())
}

pub fn strip(s: &Spec, sc: &mut Scene) -> Res<()> {
    swarm(s, sc, true)
}
pub fn beeswarm(s: &Spec, sc: &mut Scene) -> Res<()> {
    swarm(s, sc, false)
}

/// Densities of many groups, one above the other.
pub fn ridgeline(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let xs = curve_range(&g);
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(xs[0], xs[160]),
        Dom::Band(names_of(&g)),
    );
    let d: Vec<Vec<f64>> = g.iter().map(|g| density_at(&g.1, &xs)).collect();
    let top = extent(d.concat()).map_or(1.0, |e| e.1);
    let bg = sc.theme.bg;
    for (k, d) in d.iter().enumerate() {
        let base = f.y.at(k as f64) + f.y.band() * 0.45;
        // The first row stays inside the frame; the others may reach into the one above.
        let tall = f.y.band() * if k == 0 { 0.9 } else { 1.5 };
        let mut p: Vec<Point> = xs
            .iter()
            .zip(d)
            .map(|(x, d)| (f.x.at(*x), base - tall * d / top))
            .collect();
        let edge = p.clone();
        p.extend([(f.x.b, base), (f.x.a, base)]);
        sc.poly(
            &p,
            bg.mix(s.color(k), 0.55),
            format!("{}\nmedian {}", g[k].0, fmt(quantile(&g[k].1, 0.5))),
        );
        sc.line(&edge, s.color(k), 1.5);
    }
    Ok(())
}

/// The normal distribution's quantile (Acklam's approximation, error below 1.2e-9).
pub fn normal_quantile(p: f64) -> f64 {
    const A: [f64; 6] = [
        -39.69683028665376,
        220.9460984245205,
        -275.9285104469687,
        138.357751867269,
        -30.66479806614716,
        2.506628277459239,
    ];
    const B: [f64; 5] = [
        -54.47609879822406,
        161.5858368580409,
        -155.6989798598866,
        66.80131188771972,
        -13.28068155288572,
    ];
    const C: [f64; 6] = [
        -0.007784894002430293,
        -0.3223964580411365,
        -2.400758277161838,
        -2.549732539343734,
        4.374664141464968,
        2.938163982698783,
    ];
    const D: [f64; 4] = [
        0.007784695709041462,
        0.3224671290700398,
        2.445134137142996,
        3.754408661907416,
    ];
    let poly = |c: &[f64], x: f64| c.iter().fold(0.0, |a, c| a * x + c);
    let tail = |q: f64| poly(&C, q) / (poly(&D, q) * q + 1.0);
    if p < 0.02425 {
        tail((-2.0 * p.ln()).sqrt())
    } else if p > 0.97575 {
        -tail((-2.0 * (1.0 - p).ln()).sqrt())
    } else {
        let q = p - 0.5;
        let r = q * q;
        poly(&A, r) * q / (poly(&B, r) * r + 1.0)
    }
}

/// Values against those a normal distribution would have.
pub fn qq(s: &Spec, sc: &mut Scene) -> Res<()> {
    let g = groups(s)?;
    let names = names_of(&g);
    let room = head(sc, s, &named(s, &names));
    let q = |v: &[f64], i: usize| normal_quantile((i as f64 + 0.5) / v.len() as f64);
    let x = Dom::around(
        g.iter().flat_map(|g| [q(&g.1, 0), q(&g.1, g.1.len() - 1)]),
        false,
    );
    let f = frame(
        sc,
        s,
        room,
        x,
        Dom::around(g.iter().flat_map(|g| g.1.iter().copied()), false),
    );
    for (k, (name, v)) in g.iter().enumerate() {
        // Through the quartiles, so that the tails don't pull the line.
        let slope = (quantile(v, 0.75) - quantile(v, 0.25)) / 1.348_98;
        let mid = (quantile(v, 0.75) + quantile(v, 0.25)) / 2.0;
        let (a, b) = (q(v, 0), q(v, v.len() - 1));
        let cut = |z: f64| f.y.at(mid + slope * z).clamp(f.area.t, f.area.b);
        sc.dashed(&[(f.x.at(a), cut(a)), (f.x.at(b), cut(b))], s.color(k));
        for (i, x) in v.iter().enumerate().step_by((v.len() / 1500).max(1)) {
            sc.circle(
                f.at(q(v, i), *x),
                3.0,
                s.color(k).alpha(0.7),
                format!("{name}: {}\nexpected {} deviations", fmt(*x), fmt(q(v, i))),
            );
        }
    }
    sc.note("Dots on the line follow a normal distribution.");
    Ok(())
}

fn points(s: &Spec, sc: &mut Scene, bubble: bool, joined: bool) -> Res<()> {
    let d = s.series()?;
    let names: Vec<String> = d.lines.iter().map(|l| l.0.clone()).collect();
    let size = if bubble {
        Some(s.t.num(&s.field("size", &["value", "weight"], Some(Kind::Number))?)?)
    } else {
        None
    };
    let label = s
        .str("label")
        .or(s.t.has("label").then_some("label"))
        .map(|l| s.t.text(l))
        .transpose()?;
    let room = head(sc, s, &named(s, &names));
    let all = || d.lines.iter().flat_map(|l| l.1.iter());
    let x = if d.kind == Kind::Number {
        Dom::around(all().map(|p| p.0), false)
    } else {
        Dom::of_x(d.kind, &d.cats, all().map(|p| p.0))
    };
    let f = frame(sc, s, room, x, Dom::around(all().map(|p| p.1), false));
    if let Some(v) = s.opt("xSplit") {
        sc.dashed(
            &[(f.x.at(v), f.area.t), (f.x.at(v), f.area.b)],
            sc.theme.text,
        );
    }
    if let Some(v) = s.opt("ySplit") {
        sc.dashed(
            &[(f.area.l, f.y.at(v)), (f.area.r, f.y.at(v))],
            sc.theme.text,
        );
    }
    let top = size
        .as_ref()
        .and_then(|z| extent(z.iter().copied()))
        .map_or(1.0, |e| e.1.max(1e-12));
    for (k, (name, l)) in d.lines.iter().enumerate() {
        if joined {
            let p: Vec<Point> = l
                .iter()
                .filter(|p| p.1.is_finite())
                .map(|p| f.at(p.0, p.1))
                .collect();
            sc.line(&p, s.color(k), 1.5);
        }
        let mut order: Vec<_> = l.iter().filter(|p| p.1.is_finite()).collect();
        if let Some(z) = &size {
            // Large ones first, so that small ones stay visible.
            order.retain(|p| z[p.2] > 0.0);
            order.sort_by(|a, b| z[b.2].total_cmp(&z[a.2]));
        }
        for p in order {
            let r = size
                .as_ref()
                .map_or(4.0, |z| (3.0 + 27.0 * (z[p.2] / top).sqrt()).max(3.0));
            let who = label.as_ref().map_or(name.clone(), |l| l[p.2].clone());
            let big = size
                .as_ref()
                .map_or(String::new(), |z| format!("\nsize {}", fmt(z[p.2])));
            let q = f.at(p.0, p.1);
            sc.circle(
                q,
                r,
                s.color(k).alpha(if bubble { 0.6 } else { 0.8 }),
                format!(
                    "{who}\n{} {}, {} {}{big}",
                    d.x,
                    x_text(&d, p.0),
                    d.y,
                    fmt(p.1)
                ),
            );
            if label.is_some() && l.len() <= 60 {
                sc.text(
                    (q.0, q.1 - r - 7.0),
                    fit(&who, 11.0, 90.0),
                    11.0,
                    Align::Center,
                    sc.theme.muted,
                );
            }
        }
        if s.flag("trend") {
            let p: Vec<(f64, f64)> = l
                .iter()
                .filter(|p| p.1.is_finite())
                .map(|p| (p.0, p.1))
                .collect();
            if let (Some((m, c)), Some((lo, hi))) = (fitted(&p), extent(p.iter().map(|p| p.0))) {
                sc.dashed(&[f.at(lo, m * lo + c), f.at(hi, m * hi + c)], s.color(k));
                let (a, b): (Vec<f64>, Vec<f64>) = p.into_iter().unzip();
                sc.note(format!("{name}: R² {}", fmt(correlation(&a, &b).powi(2))));
            }
        }
    }
    Ok(())
}

pub fn scatter(s: &Spec, sc: &mut Scene) -> Res<()> {
    points(s, sc, false, false)
}
pub fn bubble(s: &Spec, sc: &mut Scene) -> Res<()> {
    points(s, sc, true, false)
}
pub fn connected(s: &Spec, sc: &mut Scene) -> Res<()> {
    points(s, sc, false, true)
}

pub fn error_bars(s: &Spec, sc: &mut Scene) -> Res<()> {
    let e =
        s.t.num(&s.field("error", &["err", "sd", "stderr"], Some(Kind::Number))?)?;
    let d = s.series()?;
    let first = d
        .lines
        .iter()
        .position(|l| Some(l.0.as_str()) == s.str("error"));
    let lines: Vec<_> = d
        .lines
        .iter()
        .enumerate()
        .filter(|(i, l)| Some(*i) != first && l.0 != "error")
        .map(|l| l.1.clone())
        .collect();
    let d = crate::spec::Series { lines, ..d };
    let names: Vec<String> = d.lines.iter().map(|l| l.0.clone()).collect();
    let room = head(sc, s, &named(s, &names));
    let all = || {
        d.lines
            .iter()
            .flat_map(|l| l.1.iter())
            .filter(|p| p.1.is_finite())
    };
    let ends = all().flat_map(|p| [p.1 - e[p.2].abs(), p.1 + e[p.2].abs()]);
    let f = frame(
        sc,
        s,
        room,
        Dom::of_x(d.kind, &d.cats, all().map(|p| p.0)),
        Dom::around(ends, false),
    );
    for (k, (_, l)) in d.lines.iter().enumerate() {
        for p in l.iter().filter(|p| p.1.is_finite() && e[p.2].is_finite()) {
            let (a, b) = (f.at(p.0, p.1 - e[p.2].abs()), f.at(p.0, p.1 + e[p.2].abs()));
            sc.line(&[a, b], s.color(k), 1.5);
            for q in [a, b] {
                sc.line(&[(q.0 - 5.0, q.1), (q.0 + 5.0, q.1)], s.color(k), 1.5);
            }
        }
    }
    dots(sc, &d, &f, |i| s.color(i), 4.0);
    Ok(())
}

/// x and y columns as pairs.
fn pairs(s: &Spec) -> Res<Vec<(f64, f64)>> {
    let x = s.field("x", &[], Some(Kind::Number))?;
    let y = s
        .list("y")
        .into_iter()
        .next()
        .or_else(|| {
            s.t.names
                .iter()
                .find(|n| **n != x && s.t.kind(n) == Kind::Number)
                .cloned()
        })
        .ok_or("say which column is \"y\"")?;
    let p: Vec<(f64, f64)> =
        s.t.num(&x)?
            .into_iter()
            .zip(s.t.num(&y)?)
            .filter(|p| p.0.is_finite() && p.1.is_finite())
            .collect();
    if p.is_empty() {
        Err("no row has both an x and a y".into())
    } else {
        Ok(p)
    }
}

pub fn hexbin(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = pairs(s)?;
    let room = head(sc, s, &[]);
    let key = Area {
        t: room.t + 18.0,
        ..room
    };
    let f = frame(
        sc,
        s,
        key,
        Dom::around(p.iter().map(|p| p.0), false),
        Dom::around(p.iter().map(|p| p.1), false),
    );
    let r = s.num("radius", 12.0).clamp(3.0, 60.0);
    let (dx, dy) = (r * 3f64.sqrt(), r * 1.5);
    let mut cells: std::collections::BTreeMap<(i64, i64), usize> = Default::default();
    for p in &p {
        let q = f.at(p.0, p.1);
        // The nearer centre of the two rows around the point.
        let row = (q.1 / dy).floor() as i64;
        let near = [row, row + 1].map(|j| {
            let shift = if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 };
            let i = (q.0 / dx - shift).round() as i64;
            let c = ((i as f64 + shift) * dx, j as f64 * dy);
            ((c.0 - q.0).powi(2) + (c.1 - q.1).powi(2), (i, j))
        });
        *cells
            .entry(if near[0].0 <= near[1].0 {
                near[0].1
            } else {
                near[1].1
            })
            .or_default() += 1;
    }
    let top = *cells.values().max().unwrap_or(&1);
    let th = sc.theme.clone();
    for ((i, j), n) in cells {
        let c = (
            (i as f64 + if j.rem_euclid(2) == 1 { 0.5 } else { 0.0 }) * dx,
            j as f64 * dy,
        );
        let hex: Vec<Point> = (0..6)
            .map(|k| crate::radial::polar(c, r * 0.96, TAU * k as f64 / 6.0))
            .map(|p| (p.0.clamp(f.area.l, f.area.r), p.1.clamp(f.area.t, f.area.b)))
            .collect();
        sc.poly(&hex, th.ramp(n as f64 / top as f64), format!("{n} points"));
    }
    scale_key(sc, room, "1", &top.to_string(), |t| th.ramp(t));
    Ok(())
}

/// Lines of equal density, or of equal value over a grid.
pub fn contour(s: &Spec, sc: &mut Scene) -> Res<()> {
    const N: usize = 48;
    let (gx, gy, z): (Vec<f64>, Vec<f64>, Vec<Vec<f64>>);
    if s.o.contains_key("value") {
        (gx, gy, z) = grid3(s)?;
    } else {
        let p = pairs(s)?;
        let (xs, ys): (Vec<f64>, Vec<f64>) = p.iter().copied().unzip();
        let (hx, hy) = (bandwidth(&xs) * 1.4, bandwidth(&ys) * 1.4);
        let axis = |v: &[f64], h: f64| {
            let (lo, hi) = extent(v.iter().copied()).unwrap_or((0.0, 1.0));
            (0..=N)
                .map(|i| lo - 2.0 * h + (hi - lo + 4.0 * h) * i as f64 / N as f64)
                .collect::<Vec<f64>>()
        };
        gx = axis(&xs, hx);
        gy = axis(&ys, hy);
        let near = |g: &[f64], v: &[f64], h: f64| {
            g.iter()
                .map(|g| {
                    v.iter()
                        .map(|v| (-((g - v) / h).powi(2) / 2.0).exp())
                        .collect()
                })
                .collect::<Vec<Vec<f64>>>()
        };
        let (kx, ky) = (near(&gx, &xs, hx), near(&gy, &ys, hy));
        z = ky
            .iter()
            .map(|y| {
                kx.iter()
                    .map(|x| x.iter().zip(y).map(|(a, b)| a * b).sum())
                    .collect()
            })
            .collect();
    }
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(gx[0], gx[gx.len() - 1]),
        Dom::Num(gy[0], gy[gy.len() - 1]),
    );
    let (lo, hi) = extent(z.concat()).unwrap_or((0.0, 1.0));
    let levels = s.num("levels", 8.0).clamp(1.0, 30.0) as usize;
    let th = sc.theme.clone();
    for l in 1..=levels {
        let t = l as f64 / (levels + 1) as f64;
        let v = lo + (hi - lo) * t;
        for j in 0..gy.len() - 1 {
            for i in 0..gx.len() - 1 {
                let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let mut cut = Vec::new();
                for e in 0..4 {
                    let ((ai, aj), (bi, bj)) = (c[e], c[(e + 1) % 4]);
                    let (a, b) = (z[aj][ai], z[bj][bi]);
                    if (a < v) != (b < v) {
                        let k = (v - a) / (b - a);
                        cut.push(f.at(
                            gx[ai] + (gx[bi] - gx[ai]) * k,
                            gy[aj] + (gy[bj] - gy[aj]) * k,
                        ));
                    }
                }
                for p in cut.as_chunks::<2>().0 {
                    sc.line(p, th.ramp(0.15 + 0.85 * t), 1.5);
                }
            }
        }
    }
    Ok(())
}

/// Numeric x, y and value columns as a full grid.
pub type Grid = (Vec<f64>, Vec<f64>, Vec<Vec<f64>>);

pub fn grid3(s: &Spec) -> Res<Grid> {
    let part = |n: &str| {
        s.str(n)
            .or(s.t.has(n).then_some(n))
            .map(String::from)
            .ok_or_else(|| format!("say which column is \"{n}\""))
    };
    let value = s
        .str("value")
        .or(s.t.has("z").then_some("z"))
        .map(String::from)
        .map_or_else(|| s.value(), Ok)?;
    let (x, y, v) = (
        s.t.num(&part("x")?)?,
        s.t.num(&part("y")?)?,
        s.t.num(&value)?,
    );
    let axis = |v: &[f64]| {
        let mut u: Vec<f64> = v.iter().copied().filter(|v| v.is_finite()).collect();
        u.sort_by(f64::total_cmp);
        u.dedup();
        u
    };
    let (gx, gy) = (axis(&x), axis(&y));
    if gx.len() < 2 || gy.len() < 2 || gx.len() * gy.len() > 40_000 {
        return Err("a surface needs a grid of at least 2 × 2 and at most 40,000 points".into());
    }
    let mut z = vec![vec![f64::NAN; gx.len()]; gy.len()];
    for i in (0..x.len()).filter(|i| x[*i].is_finite() && y[*i].is_finite()) {
        z[gy.partition_point(|g| *g < y[i])][gx.partition_point(|g| *g < x[i])] = v[i];
    }
    if z.iter().flatten().any(|v| !v.is_finite()) {
        return Err("every x needs a value at every y".into());
    }
    Ok((gx, gy, z))
}

/// Coloured cells with their values, from rows of names.
#[allow(clippy::too_many_arguments)]
pub fn cells(
    s: &Spec,
    sc: &mut Scene,
    xs: &[String],
    ys: &[String],
    v: &[Vec<f64>],
    range: Option<(f64, f64)>,
    unit: &str,
) {
    let (lo, hi) = range.or_else(|| extent(v.concat())).unwrap_or((0.0, 1.0));
    let both = lo < 0.0 && hi > 0.0;
    let big = lo.abs().max(hi.abs()).max(1e-300);
    let th = sc.theme.clone();
    let color = |v: f64| {
        if both {
            th.diverging(v / big)
        } else {
            th.ramp((v - lo) / (hi - lo).max(1e-300))
        }
    };
    let room = head(sc, s, &[]);
    let (a, b) = if both { (-big, big) } else { (lo, hi) };
    let room = scale_key(
        sc,
        room,
        &format!("{}{unit}", fmt(a)),
        &format!("{}{unit}", fmt(b)),
        |t| color(a + (b - a) * t),
    );
    let f = frame(sc, s, room, Dom::Band(xs.to_vec()), Dom::Band(ys.to_vec()));
    let (w, h) = (f.x.band() / 2.0, f.y.band() / 2.0);
    let gap = if w.min(h) > 4.0 { 0.75 } else { 0.0 };
    // As many decimals as leave room for the longest number.
    let round = |v: f64, d: i32| fmt((v * 10f64.powi(d)).round() / 10f64.powi(d));
    let fits = |t: &str| w * 2.0 > t.len() as f64 * 7.0;
    let least = if big >= 2.0 { 0 } else { 1 };
    let d = if big >= 100.0 {
        0
    } else {
        (least..=2)
            .rev()
            .find(|&d| {
                v.iter()
                    .flatten()
                    .filter(|v| v.is_finite())
                    .all(|v| fits(&round(*v, d)))
            })
            .unwrap_or(least)
    };
    for (j, r) in v.iter().enumerate() {
        for (i, v) in r.iter().enumerate().filter(|v| v.1.is_finite()) {
            let c = f.at(i as f64, j as f64);
            sc.rect(
                (c.0 - w + gap, c.1 - h + gap),
                (c.0 + w - gap, c.1 + h - gap),
                color(*v),
                format!("{}, {}: {}{unit}", ys[j], xs[i], fmt(*v)),
            );
            let t = round(*v, d);
            if h > 8.0 && fits(&t) {
                sc.text(c, t, 11.0, Align::Center, color(*v).ink());
            }
        }
    }
}

pub fn heatmap(s: &Spec, sc: &mut Scene) -> Res<()> {
    let x = s.x()?;
    if s.str("series").is_none() && !s.t.has("y") && s.list("y").len() != 1 {
        // Wide form: a column per cell across.
        let m = s.matrix()?;
        let v: Vec<Vec<f64>> = (0..m.cats.len())
            .map(|c| m.values.iter().map(|r| r[c]).collect())
            .collect();
        cells(s, sc, &m.names, &m.cats, &v, None, "");
        return Ok(());
    }
    let y = s
        .str("series")
        .map(String::from)
        .map_or_else(|| s.field("y", &[], None), Ok)?;
    let value = match s.str("value") {
        Some(v) => v.to_string(),
        None => {
            s.t.names
                .iter()
                .find(|n| **n != x && **n != y && s.t.kind(n) == Kind::Number)
                .cloned()
                .ok_or("say which column is \"value\"")?
        }
    };
    let (cx, cy, v) = (s.t.text(&x)?, s.t.text(&y)?, s.t.num(&value)?);
    let (ux, uy) = (unique(&cx), unique(&cy));
    let mut m = vec![vec![f64::NAN; ux.len()]; uy.len()];
    for i in 0..v.len() {
        let c = &mut m[uy.iter().position(|u| *u == cy[i]).unwrap_or(0)]
            [ux.iter().position(|u| *u == cx[i]).unwrap_or(0)];
        *c = if c.is_nan() { v[i] } else { *c + v[i] };
    }
    cells(s, sc, &ux, &uy, &m, None, "");
    Ok(())
}

/// Counts of points over a grid.
/// High-density scatter plot: bins `(x, y)` pairs into a `cols × rows` grid matching
/// `speedycharts-render/src/shaders/density.wgsl` and shades cells with a log1p perceptual ramp.
pub fn scatter_density(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = pairs(s)?;
    let cols = s.num("cols", s.num("bins", 64.0)).clamp(4.0, 256.0) as usize;
    let rows = s
        .num("rows", (cols as f64 * 0.75).round())
        .clamp(4.0, 256.0) as usize;
    let grid = crate::decimate::bin_density(&p, cols, rows)
        .ok_or("scatter_density needs at least one finite (x, y) point")?;
    let top = grid.max_count.max(1) as f64;
    let log_top = top.ln_1p().max(1e-9);
    let pad_dom = |lo: f64, hi: f64| {
        if (hi - lo).abs() < 1e-12 {
            (lo - 0.5, hi + 0.5)
        } else {
            (lo, hi)
        }
    };
    let (dom_x0, dom_x1) = pad_dom(grid.x_min, grid.x_max);
    let (dom_y0, dom_y1) = pad_dom(grid.y_min, grid.y_max);
    let dx = (dom_x1 - dom_x0) / grid.cols as f64;
    let dy = (dom_y1 - dom_y0) / grid.rows as f64;
    let th = sc.theme.clone();
    let room = head(sc, s, &[]);
    let room = scale_key(sc, room, "1", &grid.max_count.to_string(), |t| th.ramp(t));
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(dom_x0, dom_x1),
        Dom::Num(dom_y0, dom_y1),
    );
    for r in 0..grid.rows {
        for c in 0..grid.cols {
            let count = grid.bins[r * grid.cols + c];
            if count == 0 {
                continue;
            }
            let t = (count as f64).ln_1p() / log_top;
            let x0 = dom_x0 + c as f64 * dx;
            let y0 = dom_y0 + r as f64 * dy;
            sc.rect(
                f.at(x0, y0),
                f.at(x0 + dx, y0 + dy),
                th.ramp(t),
                format!(
                    "{} to {}, {} to {}\n{} points",
                    fmt(x0),
                    fmt(x0 + dx),
                    fmt(y0),
                    fmt(y0 + dy),
                    count
                ),
            );
        }
    }
    Ok(())
}

pub fn histogram2d(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = pairs(s)?;
    let n = s.num("bins", 20.0).clamp(2.0, 100.0);
    let edges = |k: usize| {
        let v = p.iter().map(|p| if k == 0 { p.0 } else { p.1 });
        let (lo, hi) = extent(v).unwrap_or((0.0, 1.0));
        bins(lo, hi, n)
    };
    let (ex, ey) = (edges(0), edges(1));
    let slot = |e: &[f64], v: f64| (((v - e[0]) / (e[1] - e[0]) + 1e-9) as usize).min(e.len() - 2);
    let mut m = vec![vec![0usize; ex.len() - 1]; ey.len() - 1];
    p.iter()
        .for_each(|p| m[slot(&ey, p.1)][slot(&ex, p.0)] += 1);
    let top = *m.iter().flatten().max().unwrap_or(&1);
    let th = sc.theme.clone();
    let room = head(sc, s, &[]);
    let room = scale_key(sc, room, "1", &top.to_string(), |t| th.ramp(t));
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(ex[0], ex[ex.len() - 1]),
        Dom::Num(ey[0], ey[ey.len() - 1]),
    );
    for (j, r) in m.iter().enumerate() {
        for (i, n) in r.iter().enumerate().filter(|n| *n.1 > 0) {
            let tip = format!(
                "{} to {}, {} to {}\n{n} points",
                fmt(ex[i]),
                fmt(ex[i + 1]),
                fmt(ey[j]),
                fmt(ey[j + 1])
            );
            sc.rect(
                f.at(ex[i], ey[j]),
                f.at(ex[i + 1], ey[j + 1]),
                th.ramp(*n as f64 / top as f64),
                tip,
            );
        }
    }
    Ok(())
}

/// How columns of numbers move together.
pub fn correlations(s: &Spec, sc: &mut Scene) -> Res<()> {
    let given = s.list("y");
    let cols: Vec<String> = if given.is_empty() {
        s.t.names
            .iter()
            .filter(|n| s.t.kind(n) == Kind::Number)
            .cloned()
            .collect()
    } else {
        given
    };
    if cols.len() < 2 {
        return Err("a correlation chart needs at least two columns of numbers".into());
    }
    let v: Vec<Vec<f64>> = cols.iter().map(|c| s.t.num(c)).collect::<Res<_>>()?;
    let m: Vec<Vec<f64>> = v
        .iter()
        .map(|a| v.iter().map(|b| correlation(a, b)).collect())
        .collect();
    cells(s, sc, &cols, &cols, &m, Some((-1.0, 1.0)), "");
    Ok(())
}

/// A value for every day, in weeks.
pub fn calendar(s: &Spec, sc: &mut Scene) -> Res<()> {
    let t = s.field("x", &["date", "time", "day"], None)?;
    let (t, v) = (s.t.num(&t)?, s.t.num(&s.value()?)?);
    let mut days: std::collections::BTreeMap<i64, f64> = Default::default();
    for (t, v) in t
        .iter()
        .zip(&v)
        .filter(|p| p.0.is_finite() && p.1.is_finite())
    {
        *days.entry((t / 86_400.0).floor() as i64).or_default() += v;
    }
    let (Some(first), Some(last)) = (days.keys().next(), days.keys().last()) else {
        return Err("a calendar needs dates".into());
    };
    let year = |d: i64| civil(d as f64 * 86_400.0).0;
    let years: Vec<i32> = (year(*first)..=year(*last)).collect();
    if years.len() > 20 {
        return Err("a calendar shows at most 20 years".into());
    }
    let (lo, hi) = extent(days.values().copied()).unwrap_or((0.0, 1.0));
    let th = sc.theme.clone();
    let both = lo < 0.0 && hi > 0.0;
    let big = lo.abs().max(hi.abs());
    let color = |v: f64| {
        if both {
            th.diverging(v / big)
        } else {
            th.ramp((v - lo) / (hi - lo).max(1e-300))
        }
    };
    let room = head(sc, s, &[]);
    let (a, b) = if both { (-big, big) } else { (lo, hi) };
    let room = scale_key(sc, room, &fmt(a), &fmt(b), |t| color(a + (b - a) * t));
    let size = ((room.w() - 40.0) / 54.0).min((room.h() / years.len() as f64 - 18.0) / 7.0);
    // 1970-01-01 was a Thursday; weeks start on Monday.
    let weekday = |d: i64| (d + 3).rem_euclid(7);
    for (k, y) in years.iter().enumerate() {
        let top = room.t + 16.0 + k as f64 * (size * 7.0 + 18.0);
        sc.text(
            (room.l, top + size * 3.5),
            y.to_string(),
            11.0,
            Align::Left,
            th.muted,
        );
        let jan = days_from_civil(*y, 1, 1);
        for d in jan..days_from_civil(y + 1, 1, 1) {
            let (_, m, day) = civil(d as f64 * 86_400.0);
            let week = (d - jan + weekday(jan)) / 7;
            let p = (
                room.l + 40.0 + week as f64 * size,
                top + weekday(d) as f64 * size,
            );
            let q = (p.0 + size - 1.0, p.1 + size - 1.0);
            match days.get(&d) {
                Some(v) => sc.rect(
                    p,
                    q,
                    color(*v),
                    format!("{day} {} {y}: {}", month_name(m), fmt(*v)),
                ),
                None => sc.rect(p, q, th.grid.alpha(0.45), None),
            }
            if day == 1 && size * 4.0 > 22.0 {
                sc.text(
                    (p.0 + size, top - 8.0),
                    month_name(m),
                    10.0,
                    Align::Left,
                    th.muted,
                );
            }
        }
    }
    Ok(())
}

/// Every pair of columns as a small scatter plot.
pub fn splom(s: &Spec, sc: &mut Scene) -> Res<()> {
    let given = s.list("y");
    let cols: Vec<String> = if given.is_empty() {
        s.t.names
            .iter()
            .filter(|n| s.t.kind(n) == Kind::Number)
            .take(6)
            .cloned()
            .collect()
    } else {
        given
    };
    if !(2..=8).contains(&cols.len()) {
        return Err("a scatter matrix needs two to eight columns of numbers".into());
    }
    let v: Vec<Vec<f64>> = cols.iter().map(|c| s.t.num(c)).collect::<Res<_>>()?;
    let group = s.str("series").map(|g| s.t.text(g)).transpose()?;
    let names = group.as_ref().map(|g| unique(g)).unwrap_or_default();
    let room = head(sc, s, &named(s, &names));
    let (w, h) = (room.w() / cols.len() as f64, room.h() / cols.len() as f64);
    let every = (s.t.rows / 400).max(1);
    let th = sc.theme.clone();
    for (j, vy) in v.iter().enumerate() {
        for (i, vx) in v.iter().enumerate() {
            let a = Area {
                l: room.l + w * i as f64,
                t: room.t + h * j as f64,
                r: room.l + w * (i + 1) as f64,
                b: room.t + h * (j + 1) as f64,
            }
            .inset(3.0);
            sc.shape(
                &[vec![(a.l, a.t), (a.r, a.t), (a.r, a.b), (a.l, a.b)]],
                th.bg,
                Some(th.grid),
                None,
            );
            if i == j {
                sc.text(
                    a.mid(),
                    fit(&cols[i], 12.0, a.w() - 8.0),
                    12.0,
                    Align::Center,
                    th.text,
                );
                continue;
            }
            let (Some(rx), Some(ry)) = (extent(vx.iter().copied()), extent(vy.iter().copied()))
            else {
                continue;
            };
            let a = a.inset(5.0);
            for k in (0..s.t.rows)
                .step_by(every)
                .filter(|k| vx[*k].is_finite() && vy[*k].is_finite())
            {
                let part = |v: f64, r: (f64, f64)| {
                    if r.1 > r.0 {
                        (v - r.0) / (r.1 - r.0)
                    } else {
                        0.5
                    }
                };
                let c = group
                    .as_ref()
                    .map_or(0, |g| names.iter().position(|n| *n == g[k]).unwrap_or(0));
                let p = (a.l + a.w() * part(vx[k], rx), a.b - a.h() * part(vy[k], ry));
                sc.circle(
                    p,
                    2.0,
                    s.color(c).alpha(0.7),
                    format!("{} {}, {} {}", cols[i], fmt(vx[k]), cols[j], fmt(vy[k])),
                );
            }
        }
    }
    if every > 1 {
        sc.note(format!("Shows every {every}th row."));
    }
    Ok(())
}

/// One line per row across an axis per column.
pub fn parallel(s: &Spec, sc: &mut Scene) -> Res<()> {
    let given = s.list("y");
    let cols: Vec<String> = if given.is_empty() {
        s.t.names
            .iter()
            .filter(|n| s.t.kind(n) == Kind::Number)
            .cloned()
            .collect()
    } else {
        given
    };
    if cols.len() < 2 {
        return Err("parallel coordinates need at least two columns of numbers".into());
    }
    let v: Vec<Vec<f64>> = cols.iter().map(|c| s.t.num(c)).collect::<Res<_>>()?;
    let by = s.str("series").map(|g| s.t.text(g)).transpose()?;
    let names = by.as_ref().map(|g| unique(g)).unwrap_or_default();
    let label = s.str("label").map(|l| s.t.text(l)).transpose()?;
    let room = head(sc, s, &named(s, &names)).inset(4.0);
    let (top, bottom) = (room.t + 30.0, room.b - 14.0);
    let x = |i: usize| room.l + 40.0 + (room.w() - 80.0) * i as f64 / (cols.len() - 1) as f64;
    let ranges: Vec<(f64, f64)> = v
        .iter()
        .map(|v| extent(v.iter().copied()).unwrap_or((0.0, 1.0)))
        .collect();
    for r in 0..s.t.rows.min(3000) {
        let p: Vec<Point> = (0..cols.len())
            .filter(|i| v[*i][r].is_finite())
            .map(|i| {
                (
                    x(i),
                    bottom
                        - (bottom - top)
                            * if ranges[i].1 > ranges[i].0 {
                                (v[i][r] - ranges[i].0) / (ranges[i].1 - ranges[i].0)
                            } else {
                                0.5
                            },
                )
            })
            .collect();
        let c = by
            .as_ref()
            .map_or(0, |g| names.iter().position(|n| *n == g[r]).unwrap_or(0));
        let who = label
            .as_ref()
            .or(by.as_ref())
            .map_or(String::new(), |l| format!("{}\n", l[r]));
        let tip = who
            + &cols
                .iter()
                .zip(&v)
                .map(|(n, v)| format!("{n} {}", fmt(v[r])))
                .collect::<Vec<_>>()
                .join("\n");
        sc.line_tip(
            &p,
            s.color(c).alpha(if s.t.rows > 100 { 0.35 } else { 0.8 }),
            1.5,
            tip,
        );
    }
    let th = sc.theme.clone();
    for (i, n) in cols.iter().enumerate() {
        sc.line(&[(x(i), top), (x(i), bottom)], th.muted, 1.0);
        let wide = (room.w() - 80.0) / (cols.len() - 1) as f64 - 8.0;
        sc.text(
            (x(i), room.t + 6.0),
            fit(n, 12.0, wide.max(40.0)),
            12.0,
            Align::Center,
            th.text,
        );
        sc.text(
            (x(i), top - 9.0),
            fmt(ranges[i].1),
            10.0,
            Align::Center,
            th.muted,
        );
        sc.text(
            (x(i), bottom + 9.0),
            fmt(ranges[i].0),
            10.0,
            Align::Center,
            th.muted,
        );
    }
    Ok(())
}

/// A range with space at both ends for arrows to reach into.
fn roomy(v: &[f64]) -> Dom {
    let (lo, hi) = extent(v.iter().copied()).unwrap_or((0.0, 1.0));
    let pad = if hi > lo { (hi - lo) * 0.12 } else { 1.0 };
    Dom::Num(lo - pad, hi + pad)
}

/// Arrows with a direction and a strength.
pub fn vector(s: &Spec, sc: &mut Scene) -> Res<()> {
    let col = |n: &str| {
        s.str(n)
            .or(s.t.has(n).then_some(n))
            .ok_or_else(|| format!("say which column is \"{n}\""))
            .and_then(|c| s.t.num(c))
    };
    let (x, y, u, v) = (col("x")?, col("y")?, col("u")?, col("v")?);
    let room = head(sc, s, &[]);
    let f = frame(sc, s, room, roomy(&x), roomy(&y));
    let big = extent(u.iter().zip(&v).map(|(u, v)| u.hypot(*v))).map_or(1.0, |e| e.1.max(1e-12));
    let long = (f.area.w() * f.area.h() / x.len() as f64)
        .sqrt()
        .clamp(8.0, 60.0)
        * 0.9;
    let th = sc.theme.clone();
    for i in (0..x.len()).filter(|i| {
        x[*i].is_finite() && y[*i].is_finite() && u[*i].is_finite() && v[*i].is_finite()
    }) {
        let size = u[i].hypot(v[i]) / big;
        let (dx, dy) = (u[i] / big * long, -v[i] / big * long);
        let p = f.at(x[i], y[i]);
        let q = (p.0 + dx, p.1 + dy);
        let c = th.ramp(0.35 + 0.65 * size);
        sc.line_tip(
            &[p, q],
            c,
            1.5,
            format!("{}, {}\nstrength {}", fmt(x[i]), fmt(y[i]), fmt(size * big)),
        );
        let tip = |a: f64| {
            (
                q.0 - (dx * a.cos() - dy * a.sin()) * 0.3,
                q.1 - (dx * a.sin() + dy * a.cos()) * 0.3,
            )
        };
        sc.poly(&[q, tip(0.45), tip(-0.45)], c, None);
    }
    Ok(())
}

/// A hundred squares, shared out.
pub fn waffle(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = crate::radial::parts(s)?;
    let names: Vec<String> = p.iter().map(|p| p.0.clone()).collect();
    let total: f64 = p.iter().map(|p| p.1).sum();
    // Whole squares that add up to 100: the largest remainders get the last ones.
    let mut n: Vec<usize> = p.iter().map(|p| (p.1 / total * 100.0) as usize).collect();
    let mut order: Vec<usize> = (0..p.len()).collect();
    order.sort_by(|a, b| {
        (p[*b].1 / total * 100.0)
            .fract()
            .total_cmp(&(p[*a].1 / total * 100.0).fract())
    });
    let left = 100 - n.iter().sum::<usize>();
    order.iter().take(left).for_each(|i| n[*i] += 1);
    let room = head(sc, s, &named(s, &names));
    let size = room.radius() / 5.0;
    let (l, t) = (room.mid().0 - size * 5.0, room.mid().1 - size * 5.0);
    let who = n
        .iter()
        .enumerate()
        .flat_map(|(i, n)| std::iter::repeat_n(i, *n));
    let round = s.flag("dots");
    for (k, i) in who.enumerate() {
        let c = (
            l + size * ((k % 10) as f64 + 0.5),
            t + size * ((k / 10) as f64 + 0.5),
        );
        let tip = format!(
            "{}: {} ({}%)",
            p[i].0,
            fmt(p[i].1),
            fmt(p[i].1 / total * 100.0)
        );
        if round {
            sc.circle(c, size * 0.42, s.color(i), tip);
        } else {
            sc.rect(
                (c.0 - size * 0.45, c.1 - size * 0.45),
                (c.0 + size * 0.45, c.1 + size * 0.45),
                s.color(i),
                tip,
            );
        }
    }
    sc.note("Each square is 1%.");
    Ok(())
}

/// Two or three circles whose areas, and pairwise overlaps, show set sizes.
pub fn venn(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (names, v) = (s.t.text(&s.label()?)?, s.t.num(&s.value()?)?);
    let sets: Vec<(&String, f64)> = names
        .iter()
        .zip(v.iter().copied())
        .filter(|p| !p.0.contains('&'))
        .collect();
    if !(2..=3).contains(&sets.len()) {
        return Err(
            "a Venn diagram takes two or three sets, and overlaps named like \"A&B\"".into(),
        );
    }
    let both = |a: &str, b: &str| {
        let same = |n: &String| {
            let p: Vec<&str> = n.split('&').map(str::trim).collect();
            p.len() == 2 && p.contains(&a) && p.contains(&b)
        };
        names.iter().position(same).map_or(0.0, |i| v[i])
    };
    let r: Vec<f64> = sets
        .iter()
        .map(|s| (s.1.max(0.0) / std::f64::consts::PI).sqrt())
        .collect();
    // The distance at which two circles share an area.
    let apart = |i: usize, j: usize| {
        let want = both(sets[i].0.trim(), sets[j].0.trim());
        let shared = |d: f64| {
            let (a, b) = (r[i], r[j]);
            if d >= a + b {
                return 0.0;
            }
            if d <= (a - b).abs() {
                return std::f64::consts::PI * a.min(b).powi(2);
            }
            let (p, q) = (
                ((d * d + a * a - b * b) / (2.0 * d * a)).acos(),
                ((d * d + b * b - a * a) / (2.0 * d * b)).acos(),
            );
            a * a * (p - (2.0 * p).sin() / 2.0) + b * b * (q - (2.0 * q).sin() / 2.0)
        };
        let (mut lo, mut hi) = ((r[i] - r[j]).abs(), r[i] + r[j]);
        for _ in 0..50 {
            let m = (lo + hi) / 2.0;
            if shared(m) > want { lo = m } else { hi = m }
        }
        (lo + hi) / 2.0
    };
    let d = apart(0, 1);
    let mut c = vec![(0.0, 0.0), (d, 0.0)];
    if sets.len() == 3 {
        let (e, g) = (apart(0, 2), apart(1, 2));
        let x = if d > 0.0 {
            (e * e - g * g + d * d) / (2.0 * d)
        } else {
            0.0
        };
        c.push((x, (e * e - x * x).max(0.0).sqrt()));
    }
    let room = head(sc, s, &[]).inset(10.0);
    let (x0, x1) =
        extent((0..c.len()).flat_map(|i| [c[i].0 - r[i], c[i].0 + r[i]])).unwrap_or((0.0, 1.0));
    let (y0, y1) =
        extent((0..c.len()).flat_map(|i| [c[i].1 - r[i], c[i].1 + r[i]])).unwrap_or((0.0, 1.0));
    let k = (room.w() / (x1 - x0)).min(room.h() / (y1 - y0));
    let m = room.mid();
    let at = |p: Point| {
        (
            m.0 + (p.0 - (x0 + x1) / 2.0) * k,
            m.1 + (p.1 - (y0 + y1) / 2.0) * k,
        )
    };
    let centre = c.iter().fold((0.0, 0.0), |a, p| {
        (a.0 + p.0 / c.len() as f64, a.1 + p.1 / c.len() as f64)
    });
    for i in 0..c.len() {
        sc.shape(
            &wedge(at(c[i]), 0.0, r[i] * k, 0.0, TAU),
            s.color(i).alpha(0.45),
            Some(s.color(i)),
            format!("{}: {}", sets[i].0, fmt(sets[i].1)),
        );
    }
    let ink = sc.theme.text;
    for i in 0..c.len() {
        let out = (c[i].0 - centre.0, c[i].1 - centre.1);
        let l = out.0.hypot(out.1).max(1e-9);
        let p = at((
            c[i].0 + out.0 / l * r[i] * 0.4,
            c[i].1 + out.1 / l * r[i] * 0.4,
        ));
        sc.label(p, sets[i].0.clone(), 13.0, Align::Center, ink, true);
        sc.text((p.0, p.1 + 16.0), fmt(sets[i].1), 12.0, Align::Center, ink);
    }
    if sets.len() == 3 {
        sc.note("With three sets the middle overlap follows from the pairs; it is not to scale.");
    }
    Ok(())
}

/// Regions nearest to each point, cut from the frame one neighbour at a time.
pub fn voronoi(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = pairs(s)?;
    if p.len() > 600 {
        return Err("a Voronoi chart takes at most 600 points".into());
    }
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::around(p.iter().map(|p| p.0), false),
        Dom::around(p.iter().map(|p| p.1), false),
    );
    let q: Vec<Point> = p.iter().map(|p| f.at(p.0, p.1)).collect();
    let (a, bg) = (f.area, sc.theme.bg);
    for (i, c) in q.iter().enumerate() {
        let mut cell = vec![(a.l, a.t), (a.r, a.t), (a.r, a.b), (a.l, a.b)];
        for o in q.iter().filter(|o| *o != c) {
            // Keep the side nearer to `c`.
            let (n, m) = (
                (o.0 - c.0, o.1 - c.1),
                ((o.0 + c.0) / 2.0, (o.1 + c.1) / 2.0),
            );
            let side = |p: &Point| (p.0 - m.0) * n.0 + (p.1 - m.1) * n.1;
            let mut next = Vec::new();
            for k in 0..cell.len() {
                let (p0, p1) = (cell[k], cell[(k + 1) % cell.len()]);
                let (d0, d1) = (side(&p0), side(&p1));
                if d0 <= 0.0 {
                    next.push(p0);
                }
                if (d0 < 0.0) != (d1 < 0.0) && d0 != d1 {
                    let t = d0 / (d0 - d1);
                    next.push((p0.0 + (p1.0 - p0.0) * t, p0.1 + (p1.1 - p0.1) * t));
                }
            }
            cell = next;
        }
        sc.shape(
            &[cell],
            s.color(i).alpha(0.35),
            Some(bg),
            format!("{}, {}", fmt(p[i].0), fmt(p[i].1)),
        );
        sc.circle(*c, 3.0, s.color(i), None);
    }
    Ok(())
}
