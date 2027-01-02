//! Bars, lines, areas and their relatives.

use crate::axes::{
    Area, Dom, Frame, draw_bands, draw_ref_lines, extent, frame, frame_dual, head, named,
};
use crate::scene::{
    Align, CrosshairPoint, CrosshairSeries, HitInfo, Point, Scene, SeriesMeta, fit, text_width,
};
use crate::spec::{Kind, Matrix, Res, Series, Spec, date_text, fmt, parse_time, unique};

pub fn x_text(s: &Series, x: f64) -> String {
    match (&s.cats, s.kind) {
        (Some(c), _) => c.get(x as usize).cloned().unwrap_or_default(),
        (_, Kind::Time) => date_text(x),
        _ => fmt(x),
    }
}

/// Smooth curve through points that never overshoots them (monotone in x).
pub fn smooth(p: &[Point]) -> Vec<Point> {
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let slope: Vec<f64> = p
        .windows(2)
        .map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0).max(1e-9))
        .collect();
    let mut m = vec![slope[0]; n];
    m[n - 1] = slope[n - 2];
    for i in 1..n - 1 {
        let (a, b) = (slope[i - 1], slope[i]);
        m[i] = if a * b <= 0.0 {
            0.0
        } else {
            2.0 * a * b / (a + b)
        };
    }
    let mut out = vec![p[0]];
    for i in 0..n - 1 {
        let h = p[i + 1].0 - p[i].0;
        for k in 1..=8 {
            let t = k as f64 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p[i].1
                + (t3 - 2.0 * t2 + t) * h * m[i]
                + (3.0 * t2 - 2.0 * t3) * p[i + 1].1
                + (t3 - t2) * h * m[i + 1];
            out.push((p[i].0 + h * t, y));
        }
    }
    out
}

fn steps(p: &[Point]) -> Vec<Point> {
    let mut out = Vec::new();
    for (i, q) in p.iter().enumerate() {
        if i > 0 {
            out.push((q.0, p[i - 1].1));
        }
        out.push(*q);
    }
    out
}

/// Runs of points without a missing value, in x order.
/// When `span_gaps` is true, missing values are dropped so the line bridges across gaps.
fn runs(l: &[(f64, f64, usize)], span_gaps: bool) -> Vec<Vec<(f64, f64)>> {
    let mut l = l.to_vec();
    l.sort_by(|a, b| a.0.total_cmp(&b.0));
    if span_gaps {
        let kept: Vec<(f64, f64)> = l
            .into_iter()
            .filter(|p| p.1.is_finite())
            .map(|p| (p.0, p.1))
            .collect();
        return if kept.is_empty() { vec![] } else { vec![kept] };
    }
    l.split(|p| !p.1.is_finite())
        .filter(|r| !r.is_empty())
        .map(|r| r.iter().map(|p| (p.0, p.1)).collect())
        .collect()
}

/// Something under the pointer for each point, unless there are too many to tell apart.
pub fn dots(
    sc: &mut Scene,
    s: &Series,
    f: &Frame,
    color: impl Fn(usize) -> crate::scene::Color,
    r: f64,
) {
    dots_dual(sc, s, f, &[], color, r);
}

pub fn dots_dual(
    sc: &mut Scene,
    s: &Series,
    f: &Frame,
    right_names: &[String],
    color: impl Fn(usize) -> crate::scene::Color,
    r: f64,
) {
    if s.lines.iter().map(|l| l.1.len()).sum::<usize>() > 2000 {
        return;
    }
    for (i, (name, l)) in s.lines.iter().enumerate() {
        let is_right = right_names.iter().any(|rn| rn == name);
        for (idx, p) in l.iter().enumerate().filter(|(_, p)| p.1.is_finite()) {
            let c = if r > 0.0 {
                color(i)
            } else {
                color(i).alpha(0.0)
            };
            let pt = if is_right {
                f.at_right(p.0, p.1)
            } else {
                f.at(p.0, p.1)
            };
            let xl = x_text(s, p.0);
            sc.circle_hit(
                pt,
                if r > 0.0 { r } else { 5.0 },
                c,
                format!("{name}\n{xl}: {}", fmt(p.1)),
                Some(HitInfo {
                    series: Some(name.clone()),
                    index: Some(idx),
                    x: Some(xl),
                    y: Some(p.1),
                    ..HitInfo::default()
                }),
            );
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Join {
    Straight,
    Step,
    Smooth,
}

fn parse_bound(s: &Spec, key: &str, is_time: bool) -> Option<f64> {
    let v = s.o.get(key)?;
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    if let Some(st) = v.as_str() {
        if is_time && let Some(t) = parse_time(st) {
            return Some(t);
        }
        return st.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    }
    None
}

fn y_dom_keys(
    s: &Spec,
    v: impl IntoIterator<Item = f64>,
    zero: bool,
    log_key: &str,
    zero_key: &str,
) -> Dom {
    let v: Vec<f64> = v.into_iter().collect();
    if s.flag(log_key)
        && let Some((lo, hi)) = extent(v.iter().copied().filter(|v| *v > 0.0))
    {
        return Dom::Log(lo * 0.9, hi * 1.1);
    }
    let zero = s.o.get(zero_key).and_then(|z| z.as_bool()).unwrap_or(zero);
    Dom::around(v, zero)
}

fn y_dom(s: &Spec, v: impl IntoIterator<Item = f64>, zero: bool) -> Dom {
    y_dom_keys(s, v, zero, "log", "zero")
}

fn clip_point(p: Point, a: Area) -> bool {
    p.0 >= a.l - 0.5 && p.0 <= a.r + 0.5 && p.1 >= a.t - 0.5 && p.1 <= a.b + 0.5
}

fn lines(s: &Spec, sc: &mut Scene, join: Join, fill: bool) -> Res<()> {
    let mut d = s.series()?;
    let hidden = s.list("hidden");
    let right_names = s.list("yRight");
    let dashed_names = s.list("dashed");
    let span_gaps = s.flag("spanGaps");
    let is_time = d.kind == Kind::Time;
    let x_min_opt = parse_bound(s, "xMin", is_time);
    let x_max_opt = parse_bound(s, "xMax", is_time);

    // Filter series points to the requested x view window while keeping full series names for the legend.
    let all_names: Vec<String> = d.lines.iter().map(|l| l.0.clone()).collect();
    let series_colors: Vec<crate::scene::Color> =
        (0..all_names.len()).map(|i| s.color(i)).collect();
    if x_min_opt.is_some() || x_max_opt.is_some() {
        let lo = x_min_opt.unwrap_or(f64::NEG_INFINITY);
        let hi = x_max_opt.unwrap_or(f64::INFINITY);
        for (_, pts) in &mut d.lines {
            pts.retain(|p| p.0 >= lo && p.0 <= hi);
        }
    }

    let is_hidden = |name: &str| hidden.iter().any(|h| h == name);
    let is_right = |name: &str| right_names.iter().any(|r| r == name);
    let is_dashed = |name: &str| dashed_names.iter().any(|dn| dn == name);

    let room = head(sc, s, &named(s, &all_names));
    let left_vals: Vec<f64> = d
        .lines
        .iter()
        .filter(|(n, _)| !is_hidden(n) && !is_right(n))
        .flat_map(|(_, l)| l.iter().map(|p| p.1))
        .collect();
    let right_vals: Vec<f64> = d
        .lines
        .iter()
        .filter(|(n, _)| !is_hidden(n) && is_right(n))
        .flat_map(|(_, l)| l.iter().map(|p| p.1))
        .collect();
    let has_right = !right_vals.is_empty();
    let y_left = if left_vals.is_empty() && has_right {
        y_dom(s, right_vals.iter().copied(), fill)
    } else {
        y_dom(s, left_vals, fill)
    };
    let y_right_dom = has_right.then(|| y_dom_keys(s, right_vals, false, "logRight", "zeroRight"));
    let right_color = d
        .lines
        .iter()
        .position(|(n, _)| is_right(n))
        .map(|i| series_colors[i]);

    let x_dom = if let (None, Some(lo), Some(hi)) = (&d.cats, x_min_opt, x_max_opt)
        && hi > lo
    {
        if is_time {
            Dom::Time(lo, hi)
        } else {
            Dom::Num(lo, hi)
        }
    } else {
        Dom::of_x(
            d.kind,
            &d.cats,
            d.lines
                .iter()
                .filter(|(n, _)| !is_hidden(n))
                .flat_map(|(_, l)| l.iter().map(|p| p.0)),
        )
    };
    let f = frame_dual(sc, s, room, x_dom, y_left, y_right_dom, right_color);
    draw_bands(sc, s, &f);

    let join = if s.flag("smooth") { Join::Smooth } else { join };
    type VisibleLine = (String, Vec<(f64, f64, usize)>);
    let mut visible_lines: Vec<VisibleLine> = Vec::new();
    let mut crosshair_data: Vec<CrosshairSeries> = Vec::new();
    let mut series_meta: Vec<SeriesMeta> = Vec::new();

    for (i, (name, l)) in d.lines.iter().enumerate() {
        let hid = is_hidden(name);
        let right = is_right(name);
        series_meta.push(SeriesMeta {
            name: name.clone(),
            color: series_colors[i],
            axis: if right { "right" } else { "left" },
            hidden: hid,
        });
        if hid {
            continue;
        }
        let col = series_colors[i];
        let dashed = is_dashed(name);
        let map_pt = |p: (f64, f64)| {
            if right {
                f.at_right(p.0, p.1)
            } else {
                f.at(p.0, p.1)
            }
        };
        for run in runs(l, span_gaps) {
            let px: Vec<Point> = run.iter().map(|p| map_pt(*p)).collect();
            let px = match join {
                Join::Straight => px,
                Join::Step => steps(&px),
                Join::Smooth => smooth(&px),
            };
            if px.len() == 1 && clip_point(px[0], f.area) {
                sc.circle(px[0], 3.0, col, None);
            }
            if fill && px.len() > 1 {
                let y_ax = if right {
                    f.y_right.as_ref().unwrap_or(&f.y)
                } else {
                    &f.y
                };
                let base = y_ax.at(0.0).clamp(f.area.t, f.area.b);
                let mut p = px.clone();
                p.push((px[px.len() - 1].0, base));
                p.push((px[0].0, base));
                sc.poly(&p, col.alpha(0.25), None);
            }
            sc.line_styled(&px, col, 2.0, dashed);
        }
        // Downsample crosshair points cleanly so huge series stay fast.
        let finite: Vec<(f64, f64)> = {
            let mut tmp: Vec<(f64, f64)> = l
                .iter()
                .filter(|p| p.1.is_finite())
                .map(|p| (p.0, p.1))
                .collect();
            tmp.sort_by(|a, b| a.0.total_cmp(&b.0));
            tmp
        };
        let max_ch = (s.num("maxPoints", 2000.0).clamp(64.0, 20_000.0)) as usize;
        let sampled = crate::decimate::lttb(&finite, max_ch);
        let pts = sampled
            .iter()
            .map(|(xv, yv)| {
                let pt = map_pt((*xv, *yv));
                CrosshairPoint {
                    x: *xv,
                    px: pt.0 as f32,
                    py: pt.1 as f32,
                    x_label: x_text(&d, *xv),
                    y: *yv,
                }
            })
            .collect();
        crosshair_data.push(CrosshairSeries {
            name: name.clone(),
            color: col,
            axis: if right { "right" } else { "left" },
            points: pts,
        });
        visible_lines.push((name.clone(), l.clone()));
    }
    draw_ref_lines(sc, s, &f);

    let vis_series = Series {
        x: d.x.clone(),
        y: d.y.clone(),
        kind: d.kind,
        cats: d.cats.clone(),
        lines: visible_lines,
    };
    let show_pts = s.flag("points");
    dots_dual(
        sc,
        &vis_series,
        &f,
        &right_names,
        |idx| {
            let name = &vis_series.lines[idx].0;
            let orig = all_names.iter().position(|n| n == name).unwrap_or(idx);
            series_colors[orig]
        },
        if show_pts { 3.0 } else { 0.0 },
    );
    sc.set_plot(f.axis_meta(series_meta, crosshair_data));
    Ok(())
}

pub fn line(s: &Spec, sc: &mut Scene) -> Res<()> {
    lines(s, sc, Join::Straight, false)
}
pub fn step(s: &Spec, sc: &mut Scene) -> Res<()> {
    lines(s, sc, Join::Step, false)
}
pub fn spline(s: &Spec, sc: &mut Scene) -> Res<()> {
    lines(s, sc, Join::Smooth, false)
}
pub fn area(s: &Spec, sc: &mut Scene) -> Res<()> {
    lines(s, sc, Join::Straight, true)
}

#[derive(Clone, Copy, PartialEq)]
enum Stack {
    Sum,
    Percent,
    Stream,
}

fn stacked(s: &Spec, sc: &mut Scene, how: Stack) -> Res<()> {
    let d = s.series()?;
    let mut xs: Vec<f64> = d
        .lines
        .iter()
        .flat_map(|l| l.1.iter().map(|p| p.0))
        .collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let at = |x: f64| xs.partition_point(|v| *v < x);
    let mut v = vec![vec![0.0; xs.len()]; d.lines.len()];
    for (k, (_, l)) in d.lines.iter().enumerate() {
        for p in l.iter().filter(|p| p.1.is_finite()) {
            if p.1 < 0.0 {
                return Err("a stacked area needs values of zero or more".into());
            }
            v[k][at(p.0)] += p.1;
        }
    }
    let total: Vec<f64> = (0..xs.len())
        .map(|i| v.iter().map(|r| r[i]).sum())
        .collect();
    if how == Stack::Percent {
        for r in &mut v {
            r.iter_mut()
                .zip(&total)
                .for_each(|(a, t)| *a = if *t > 0.0 { *a / t * 100.0 } else { 0.0 });
        }
    }
    let mut edge: Vec<f64> = if how == Stack::Stream {
        total.iter().map(|t| -t / 2.0).collect()
    } else {
        vec![0.0; xs.len()]
    };
    let top = extent(total)
        .map(|t| t.1)
        .filter(|t| *t > 0.0)
        .unwrap_or(1.0);
    let y = match how {
        Stack::Sum => Dom::around([0.0, top], true),
        Stack::Percent => Dom::Num(0.0, 100.0),
        Stack::Stream => Dom::Num(-top / 2.0, top / 2.0),
    };
    let names: Vec<String> = d.lines.iter().map(|l| l.0.clone()).collect();
    let room = head(sc, s, &named(s, &names));
    let f = frame(
        sc,
        s,
        room,
        Dom::of_x(d.kind, &d.cats, xs.iter().copied()),
        y,
    );
    for (k, r) in v.iter().enumerate() {
        let next: Vec<f64> = edge.iter().zip(r).map(|(a, b)| a + b).collect();
        let curve = |e: &[f64]| {
            let p: Vec<Point> = xs.iter().zip(e).map(|(x, y)| f.at(*x, *y)).collect();
            if how == Stack::Stream || s.flag("smooth") {
                smooth(&p)
            } else {
                p
            }
        };
        let mut p = curve(&next);
        p.extend(curve(&edge).into_iter().rev());
        sc.poly(&p, s.color(k).alpha(0.85), names[k].clone());
        if xs.len() * v.len() <= 2000 {
            for (i, x) in xs.iter().enumerate().filter(|(i, _)| r[*i] > 0.0) {
                let unit = if how == Stack::Percent { "%" } else { "" };
                let c = s.color(k).alpha(0.0);
                sc.circle(
                    f.at(*x, (edge[i] + next[i]) / 2.0),
                    6.0,
                    c,
                    format!("{}\n{}: {}{unit}", names[k], x_text(&d, *x), fmt(r[i])),
                );
            }
        }
        edge = next;
    }
    Ok(())
}

pub fn stacked_area(s: &Spec, sc: &mut Scene) -> Res<()> {
    stacked(s, sc, Stack::Sum)
}
pub fn percent_area(s: &Spec, sc: &mut Scene) -> Res<()> {
    stacked(s, sc, Stack::Percent)
}
pub fn stream(s: &Spec, sc: &mut Scene) -> Res<()> {
    stacked(s, sc, Stack::Stream)
}

/// Sort categories by their total when asked ("desc" or "asc").
fn sorted(s: &Spec, m: &mut Matrix) {
    let Some(how) = s.str("sort") else {
        return;
    };
    let total: Vec<f64> = (0..m.cats.len())
        .map(|c| {
            m.values
                .iter()
                .map(|r| r[c])
                .filter(|v| v.is_finite())
                .sum()
        })
        .collect();
    let mut order: Vec<usize> = (0..m.cats.len()).collect();
    order.sort_by(|a, b| total[*b].total_cmp(&total[*a]));
    if how == "asc" {
        order.reverse();
    }
    m.cats = order.iter().map(|i| m.cats[*i].clone()).collect();
    for r in &mut m.values {
        *r = order.iter().map(|i| r[*i]).collect();
    }
}

/// A frame with categories along the bottom, or down the side.
fn cat_frame(sc: &mut Scene, s: &Spec, room: Area, cats: &[String], y: Dom, flat: bool) -> Frame {
    let c = Dom::Band(cats.to_vec());
    if flat {
        frame(sc, s, room, y, c)
    } else {
        frame(sc, s, room, c, y)
    }
}

/// A bar over part of category `c` (`from`..`to` of its band) between two values.
#[allow(clippy::too_many_arguments)]
fn bar_at(
    sc: &mut Scene,
    f: &Frame,
    flat: bool,
    c: usize,
    from: f64,
    to: f64,
    v: (f64, f64),
    color: crate::scene::Color,
    tip: String,
    hit: Option<HitInfo>,
) {
    let (band, value) = if flat { (&f.y, &f.x) } else { (&f.x, &f.y) };
    let mid = band.at(c as f64);
    let w = band.band();
    let (a, b) = (mid + (from - 0.5) * w, mid + (to - 0.5) * w);
    let (p, q) = (value.at(v.0), value.at(v.1));
    let (p, q) = if flat {
        ((p, a), (q, b))
    } else {
        ((a, p), (b, q))
    };
    sc.rect_hit(p, q, color, tip, hit);
}

#[derive(Clone, Copy, PartialEq)]
enum Bars {
    Side,
    Stacked,
    Percent,
}

fn bars(s: &Spec, sc: &mut Scene, how: Bars) -> Res<()> {
    let mut m = s.matrix()?;
    sorted(s, &mut m);
    let flat = s.flag("horizontal");
    if how == Bars::Percent {
        for c in 0..m.cats.len() {
            let t: f64 = m
                .values
                .iter()
                .map(|r| r[c].abs())
                .filter(|v| v.is_finite())
                .sum();
            m.values
                .iter_mut()
                .for_each(|r| r[c] *= if t > 0.0 { 100.0 / t } else { 0.0 });
        }
    }
    let ends: Vec<f64> = if how == Bars::Side {
        m.values.concat()
    } else {
        (0..m.cats.len())
            .flat_map(|c| {
                let v = m.values.iter().map(|r| r[c]).filter(|v| v.is_finite());
                [
                    v.clone().filter(|v| *v > 0.0).sum::<f64>(),
                    v.filter(|v| *v < 0.0).sum(),
                ]
            })
            .collect()
    };
    let y = if how == Bars::Percent && ends.iter().all(|v| *v >= 0.0) {
        Dom::Num(0.0, 100.0)
    } else {
        Dom::around(ends, true)
    };
    let room = head(sc, s, &named(s, &m.names));
    let f = cat_frame(sc, s, room, &m.cats, y, flat);
    draw_bands(sc, s, &f);
    let n = m.names.len() as f64;
    let mut sums = vec![(0.0, 0.0); m.cats.len()];
    let own = m.names.len() == 1 && s.o.contains_key("colors");
    for (k, r) in m.values.iter().enumerate() {
        for (c, v) in r.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            let unit = if how == Bars::Percent { "%" } else { "" };
            let tip = if n > 1.0 {
                format!("{}\n{}: {}{unit}", m.cats[c], m.names[k], fmt(*v))
            } else {
                format!("{}: {}{unit}", m.cats[c], fmt(*v))
            };
            let color = s.color(if own { c } else { k });
            let hit = Some(HitInfo {
                series: Some(m.names[k].clone()),
                index: Some(c),
                x: Some(m.cats[c].clone()),
                y: Some(*v),
                ..HitInfo::default()
            });
            if how == Bars::Side {
                let w = 0.8 / n;
                bar_at(
                    sc,
                    &f,
                    flat,
                    c,
                    0.1 + w * k as f64,
                    0.1 + w * (k as f64 + 0.94),
                    (0.0, *v),
                    color,
                    tip,
                    hit,
                );
            } else {
                let sum = if *v < 0.0 {
                    &mut sums[c].1
                } else {
                    &mut sums[c].0
                };
                let from = *sum;
                *sum += v;
                bar_at(sc, &f, flat, c, 0.12, 0.88, (from, *sum), color, tip, hit);
            }
        }
    }
    draw_ref_lines(sc, s, &f);
    zero_line(sc, &f, flat);
    let smeta = m
        .names
        .iter()
        .enumerate()
        .map(|(k, nm)| SeriesMeta {
            name: nm.clone(),
            color: s.color(k),
            axis: "left",
            hidden: false,
        })
        .collect();
    sc.set_plot(f.axis_meta(smeta, Vec::new()));
    Ok(())
}

fn zero_line(sc: &mut Scene, f: &Frame, flat: bool) {
    let c = sc.theme.muted;
    if flat {
        let x = f.x.at(0.0);
        sc.line(&[(x, f.area.t), (x, f.area.b)], c, 1.0);
    } else {
        let y = f.y.at(0.0);
        sc.line(&[(f.area.l, y), (f.area.r, y)], c, 1.0);
    }
}

pub fn bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    bars(s, sc, Bars::Side)
}
pub fn stacked_bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    bars(s, sc, Bars::Stacked)
}
pub fn percent_bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    bars(s, sc, Bars::Percent)
}

/// Bars for the first value column, lines for the others on a scale of their own.
pub fn combo(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    if m.names.len() < 2 {
        return Err("a combo chart needs two columns of numbers: bars, then lines".into());
    }
    let room = head(sc, s, &named(s, &m.names));
    let y2_dom = y_dom_keys(s, m.values[1..].concat(), false, "logRight", "zeroRight");
    let f = frame_dual(
        sc,
        s,
        room,
        Dom::Band(m.cats.clone()),
        Dom::around(m.values[0].iter().copied(), true),
        Some(y2_dom),
        Some(s.color(1)),
    );
    draw_bands(sc, s, &f);
    for (c, v) in m.values[0]
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
    {
        bar_at(
            sc,
            &f,
            false,
            c,
            0.15,
            0.85,
            (0.0, *v),
            s.color(0).alpha(0.8),
            format!("{}\n{}: {}", m.cats[c], m.names[0], fmt(*v)),
            Some(HitInfo {
                series: Some(m.names[0].clone()),
                index: Some(c),
                x: Some(m.cats[c].clone()),
                y: Some(*v),
                ..HitInfo::default()
            }),
        );
    }
    for (k, r) in m.values.iter().enumerate().skip(1) {
        let p: Vec<Point> = r
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_finite())
            .map(|(c, v)| f.at_right(c as f64, *v))
            .collect();
        sc.line(&p, s.color(k), 2.0);
        for (c, v) in r.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            sc.circle_hit(
                f.at_right(c as f64, *v),
                3.0,
                s.color(k),
                format!("{}\n{}: {}", m.cats[c], m.names[k], fmt(*v)),
                Some(HitInfo {
                    series: Some(m.names[k].clone()),
                    index: Some(c),
                    x: Some(m.cats[c].clone()),
                    y: Some(*v),
                    ..HitInfo::default()
                }),
            );
        }
    }
    draw_ref_lines(sc, s, &f);
    let smeta = m
        .names
        .iter()
        .enumerate()
        .map(|(k, nm)| SeriesMeta {
            name: nm.clone(),
            color: s.color(k),
            axis: if k == 0 { "left" } else { "right" },
            hidden: false,
        })
        .collect();
    sc.set_plot(f.axis_meta(smeta, Vec::new()));
    sc.note("The lines use the scale on the right.");
    Ok(())
}

pub fn lollipop(s: &Spec, sc: &mut Scene) -> Res<()> {
    let mut m = s.matrix()?;
    sorted(s, &mut m);
    let flat = s.flag("horizontal");
    let room = head(sc, s, &[]);
    let f = cat_frame(
        sc,
        s,
        room,
        &m.cats,
        Dom::around(m.values[0].iter().copied(), true),
        flat,
    );
    for (c, v) in m.values[0]
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
    {
        let at = |v: f64| {
            if flat {
                (f.x.at(v), f.y.at(c as f64))
            } else {
                (f.x.at(c as f64), f.y.at(v))
            }
        };
        sc.line(&[at(0.0), at(*v)], s.color(0), 2.0);
        sc.circle(
            at(*v),
            6.0,
            s.color(0),
            format!("{}: {}", m.cats[c], fmt(*v)),
        );
    }
    Ok(())
}

/// Two or more values per category, joined.
pub fn dumbbell(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    if m.names.len() < 2 {
        return Err("a dumbbell chart needs two values per category".into());
    }
    let room = head(sc, s, &named(s, &m.names));
    let f = frame(
        sc,
        s,
        room,
        Dom::around(m.values.concat(), false),
        Dom::Band(m.cats.clone()),
    );
    for c in 0..m.cats.len() {
        let y = f.y.at(c as f64);
        if let Some((lo, hi)) = extent(m.values.iter().map(|r| r[c])) {
            sc.line(&[(f.x.at(lo), y), (f.x.at(hi), y)], sc.theme.muted, 3.0);
        }
        for (k, r) in m
            .values
            .iter()
            .enumerate()
            .filter(|(_, r)| r[c].is_finite())
        {
            sc.circle(
                (f.x.at(r[c]), y),
                6.0,
                s.color(k),
                format!("{}\n{}: {}", m.cats[c], m.names[k], fmt(r[c])),
            );
        }
    }
    Ok(())
}

/// Lines between columns: one per series, named at both ends.
fn between(s: &Spec, sc: &mut Scene, rank: bool) -> Res<()> {
    let mut m = s.matrix()?;
    let raw = m.values.clone();
    if rank {
        for c in 0..m.cats.len() {
            let mut order: Vec<usize> = (0..m.names.len())
                .filter(|k| raw[*k][c].is_finite())
                .collect();
            order.sort_by(|a, b| raw[*b][c].total_cmp(&raw[*a][c]));
            order
                .iter()
                .enumerate()
                .for_each(|(i, k)| m.values[*k][c] = i as f64);
        }
    }
    let mut room = head(sc, s, &[]);
    let wide = m
        .names
        .iter()
        .map(|n| text_width(n, 12.0))
        .fold(0.0, f64::max)
        .min(room.w() * 0.25)
        + 10.0;
    room.r -= wide;
    let y = if rank {
        Dom::Band((1..=m.names.len()).map(|i| i.to_string()).collect())
    } else {
        Dom::around(m.values.concat(), false)
    };
    let f = frame(sc, s, room, Dom::Band(m.cats.clone()), y);
    for (k, r) in m.values.iter().enumerate() {
        let p: Vec<(usize, Point)> = r
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_finite())
            .map(|(c, v)| (c, f.at(c as f64, *v)))
            .collect();
        let line: Vec<Point> = p.iter().map(|p| p.1).collect();
        sc.line(
            &if rank { smooth(&line) } else { line },
            s.color(k),
            if rank { 3.0 } else { 2.0 },
        );
        for (c, q) in &p {
            let place = if rank {
                format!(" (rank {})", r[*c] + 1.0)
            } else {
                String::new()
            };
            sc.circle(
                *q,
                5.0,
                s.color(k),
                format!("{}\n{}: {}{place}", m.names[k], m.cats[*c], fmt(raw[k][*c])),
            );
        }
        if let Some((_, q)) = p.last() {
            sc.text(
                (q.0 + 10.0, q.1),
                fit(&m.names[k], 12.0, wide),
                12.0,
                Align::Left,
                s.color(k),
            );
        }
    }
    Ok(())
}

pub fn slope(s: &Spec, sc: &mut Scene) -> Res<()> {
    between(s, sc, false)
}
pub fn bump(s: &Spec, sc: &mut Scene) -> Res<()> {
    between(s, sc, true)
}

/// Each value added to the ones before; rows whose `total` is true start from zero.
pub fn waterfall(s: &Spec, sc: &mut Scene) -> Res<()> {
    let x = s.x()?;
    let names = s.t.text(&x)?;
    let v = s.t.num(&s.value()?)?;
    let totals: Vec<bool> = match s.str("total").or(s.t.has("total").then_some("total")) {
        Some(c) => {
            s.t.text(c)?
                .iter()
                .map(|t| t == "true" || t == "1")
                .collect()
        }
        None => vec![false; names.len()],
    };
    let mut at = 0.0;
    let mut bars = Vec::new();
    for (i, v) in v.iter().enumerate() {
        let v = if v.is_finite() { *v } else { 0.0 };
        // A total with no value of its own shows the sum so far.
        let (from, to) = if totals[i] {
            (0.0, if v != 0.0 { v } else { at })
        } else {
            (at, at + v)
        };
        bars.push((from, to));
        at = to;
    }
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::Band(names.clone()),
        Dom::around(bars.iter().flat_map(|b| [b.0, b.1]), true),
    );
    let th = sc.theme.clone();
    for (i, (from, to)) in bars.iter().enumerate() {
        let color = if totals[i] {
            s.color(0)
        } else if to >= from {
            th.up
        } else {
            th.down
        };
        let tip = if totals[i] {
            format!("{}: {}", names[i], fmt(*to))
        } else {
            format!(
                "{}: {}{}\nso far {}",
                names[i],
                if to >= from { "+" } else { "" },
                fmt(to - from),
                fmt(*to)
            )
        };
        bar_at(sc, &f, false, i, 0.15, 0.85, (*from, *to), color, tip, None);
        if i + 1 < bars.len() {
            let y = f.y.at(*to);
            sc.dashed(
                &[(f.x.at(i as f64 + 0.35), y), (f.x.at(i as f64 + 0.65), y)],
                th.muted,
            );
        }
    }
    zero_line(sc, &f, false);
    Ok(())
}

/// Bars from most to least, with the share they add up to.
pub fn pareto(s: &Spec, sc: &mut Scene) -> Res<()> {
    let mut m = s.matrix()?;
    if m.values[0].iter().any(|v| *v < 0.0) {
        return Err("a Pareto chart needs values of zero or more".into());
    }
    m.values.truncate(1);
    let mut order: Vec<usize> = (0..m.cats.len())
        .filter(|c| m.values[0][*c].is_finite())
        .collect();
    order.sort_by(|a, b| m.values[0][*b].total_cmp(&m.values[0][*a]));
    let v: Vec<f64> = order.iter().map(|c| m.values[0][*c]).collect();
    let total: f64 = v.iter().sum();
    let mut room = head(sc, s, &[]);
    room.r -= 40.0;
    let cats: Vec<String> = order.iter().map(|c| m.cats[*c].clone()).collect();
    let f = frame(
        sc,
        s,
        room,
        Dom::Band(cats.clone()),
        Dom::Num(0.0, total.max(1e-12)),
    );
    let mut sum = 0.0;
    let mut p = Vec::new();
    for (i, v) in v.iter().enumerate() {
        sum += v;
        let share = format!(
            "{}: {} ({}%)\nwith those before: {}%",
            cats[i],
            fmt(*v),
            fmt(v / total * 100.0),
            fmt(sum / total * 100.0)
        );
        bar_at(
            sc,
            &f,
            false,
            i,
            0.08,
            0.92,
            (0.0, *v),
            s.color(0),
            share,
            None,
        );
        p.push(f.at(i as f64, sum));
    }
    sc.line(&p, s.color(1), 2.0);
    p.iter().for_each(|p| sc.circle(*p, 3.0, s.color(1), None));
    for i in 0..=4 {
        sc.text(
            (f.area.r + 7.0, f.y.at(total * i as f64 / 4.0)),
            format!("{}%", i * 25),
            11.0,
            Align::Left,
            s.color(1),
        );
    }
    Ok(())
}

fn low_high(s: &Spec) -> Res<(Vec<f64>, Vec<f64>)> {
    let (lo, hi) = (
        s.field("low", &["from", "start", "min"], Some(Kind::Number))?,
        s.field("high", &["to", "end", "max"], Some(Kind::Number))?,
    );
    Ok((s.t.num(&lo)?, s.t.num(&hi)?))
}

pub fn range_bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    let names = s.t.text(&s.x()?)?;
    let (lo, hi) = low_high(s)?;
    let cats = unique(&names);
    let flat = s.flag("horizontal");
    let room = head(sc, s, &[]);
    let f = cat_frame(
        sc,
        s,
        room,
        &cats,
        Dom::around(lo.iter().chain(&hi).copied(), false),
        flat,
    );
    for i in (0..names.len()).filter(|i| lo[*i].is_finite() && hi[*i].is_finite()) {
        let c = cats.iter().position(|c| *c == names[i]).unwrap_or(0);
        bar_at(
            sc,
            &f,
            flat,
            c,
            0.2,
            0.8,
            (lo[i], hi[i]),
            s.color(0),
            format!("{}: {} to {}", names[i], fmt(lo[i]), fmt(hi[i])),
            None,
        );
    }
    Ok(())
}

/// A band between a low and a high, with `y` as a line if there is one.
pub fn range_area(s: &Spec, sc: &mut Scene) -> Res<()> {
    let x = s.x()?;
    let kind = s.t.kind(&x);
    let cats = (kind == Kind::Text).then(|| s.t.text(&x)).transpose()?;
    let xs = if cats.is_some() {
        (0..s.t.rows).map(|i| i as f64).collect()
    } else {
        s.t.num(&x)?
    };
    let (lo, hi) = low_high(s)?;
    let mid = s
        .str("y")
        .or(s.t.has("y").then_some("y"))
        .map(|y| s.t.num(y))
        .transpose()?;
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::of_x(kind, &cats, xs.iter().copied()),
        Dom::around(lo.iter().chain(&hi).copied(), false),
    );
    let ok: Vec<usize> = (0..xs.len())
        .filter(|i| xs[*i].is_finite() && lo[*i].is_finite() && hi[*i].is_finite())
        .collect();
    let mut p: Vec<Point> = ok.iter().map(|i| f.at(xs[*i], hi[*i])).collect();
    p.extend(ok.iter().rev().map(|i| f.at(xs[*i], lo[*i])));
    sc.poly(&p, s.color(0).alpha(0.3), None);
    if let Some(m) = mid {
        let p: Vec<Point> = ok
            .iter()
            .filter(|i| m[**i].is_finite())
            .map(|i| f.at(xs[*i], m[*i]))
            .collect();
        sc.line(&p, s.color(0), 2.0);
    }
    for i in ok.iter().take(2000) {
        let name = cats.as_ref().map_or_else(
            || {
                if kind == Kind::Time {
                    date_text(xs[*i])
                } else {
                    fmt(xs[*i])
                }
            },
            |c| c[*i].clone(),
        );
        sc.circle(
            f.at(xs[*i], (lo[*i] + hi[*i]) / 2.0),
            6.0,
            s.color(0).alpha(0.0),
            format!("{name}: {} to {}", fmt(lo[*i]), fmt(hi[*i])),
        );
    }
    Ok(())
}

/// A measure against its target, over bands from poor to good.
pub fn bullet(s: &Spec, sc: &mut Scene) -> Res<()> {
    let names = s.t.text(&s.label()?)?;
    let v = s.t.num(&s.value()?)?;
    let col = |n: &str| {
        s.str(n)
            .or(s.t.has(n).then_some(n))
            .map(|c| s.t.num(c))
            .transpose()
    };
    let (target, max) = (col("target")?, col("max")?);
    let th = sc.theme.clone();
    let room = head(sc, s, &[]);
    let wide = names
        .iter()
        .map(|n| text_width(n, 12.0))
        .fold(0.0, f64::max)
        .min(room.w() * 0.3)
        + 10.0;
    let h = room.h() / names.len() as f64;
    for i in 0..names.len() {
        let t = target.as_ref().map_or(f64::NAN, |t| t[i]);
        let top = max
            .as_ref()
            .map(|m| m[i])
            .filter(|m| *m > 0.0)
            .unwrap_or_else(|| crate::axes::nice(v[i].max(t).max(1e-9) * 1.1));
        let y = room.t + h * (i as f64 + 0.5);
        let x = |v: f64| room.l + wide + (room.w() - wide - 50.0) * (v / top).clamp(0.0, 1.0);
        sc.text(
            (room.l + wide - 10.0, y),
            fit(&names[i], 12.0, wide - 10.0),
            12.0,
            Align::Right,
            th.text,
        );
        let half = (h * 0.3).min(22.0);
        for (k, (a, b)) in [(0.0, 0.5), (0.5, 0.75), (0.75, 1.0)]
            .into_iter()
            .enumerate()
        {
            sc.rect(
                (x(a * top), y - half),
                (x(b * top), y + half),
                th.muted.alpha(0.42 - 0.13 * k as f64),
                None,
            );
        }
        let tip = if t.is_finite() {
            format!("{}: {}, target {}", names[i], fmt(v[i]), fmt(t))
        } else {
            format!("{}: {}", names[i], fmt(v[i]))
        };
        sc.rect(
            (x(0.0), y - half * 0.4),
            (x(v[i]), y + half * 0.4),
            s.color(0),
            tip,
        );
        if t.is_finite() {
            sc.line(
                &[(x(t), y - half * 0.8), (x(t), y + half * 0.8)],
                th.text,
                3.0,
            );
        }
        sc.text((room.r, y), fmt(v[i]), 12.0, Align::Right, th.text);
    }
    Ok(())
}

/// Tasks over time, one row each.
pub fn gantt(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (a, b) = (
        s.field("start", &["from", "low"], None)?,
        s.field("end", &["to", "finish", "high"], None)?,
    );
    let label = s.field("label", &["task", "name", "x"], Some(Kind::Text))?;
    let (names, start, end) = (s.t.text(&label)?, s.t.num(&a)?, s.t.num(&b)?);
    let group = s.str("series").map(|g| s.t.text(g)).transpose()?;
    let groups = group.as_ref().map(|g| unique(g)).unwrap_or_default();
    let done = s
        .str("progress")
        .or(s.t.has("progress").then_some("progress"))
        .map(|c| s.t.num(c))
        .transpose()?;
    let rows = unique(&names);
    let room = head(sc, s, &named(s, &groups));
    let x = Dom::of_x(s.t.kind(&a), &None, start.iter().chain(&end).copied());
    let text = |v: f64| {
        if s.t.kind(&a) == Kind::Time {
            date_text(v)
        } else {
            fmt(v)
        }
    };
    let f = frame(sc, s, room, x, Dom::Band(rows.clone()));
    for i in (0..names.len()).filter(|i| start[*i].is_finite() && end[*i].is_finite()) {
        let row = rows.iter().position(|r| *r == names[i]).unwrap_or(0);
        let c = s.color(
            group
                .as_ref()
                .map_or(0, |g| groups.iter().position(|x| *x == g[i]).unwrap_or(0)),
        );
        let tip = format!("{}\n{} to {}", names[i], text(start[i]), text(end[i]));
        let (y, h) = (f.y.at(row as f64), f.y.band() * 0.32);
        if end[i] <= start[i] {
            // A moment, not a stretch of time.
            let x = f.x.at(start[i]);
            sc.poly(
                &[(x - 7.0, y), (x, y - 7.0), (x + 7.0, y), (x, y + 7.0)],
                c,
                tip,
            );
            continue;
        }
        let (x0, x1) = (f.x.at(start[i]), f.x.at(end[i]));
        let part = done.as_ref().map(|d| d[i]).filter(|d| d.is_finite());
        sc.rect(
            (x0, y - h),
            (x1, y + h),
            if part.is_some() { c.alpha(0.4) } else { c },
            tip.clone(),
        );
        if let Some(p) = part {
            let p = (if p > 1.0 { p / 100.0 } else { p }).clamp(0.0, 1.0);
            sc.rect(
                (x0, y - h),
                (x0 + (x1 - x0) * p, y + h),
                c,
                format!("{tip}\n{}% done", fmt(p * 100.0)),
            );
        }
    }
    Ok(())
}

/// Stacked shares whose widths are shares too.
pub fn marimekko(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    let v = |k: usize, c: usize| m.values[k][c].max(0.0);
    let v = |k: usize, c: usize| if v(k, c).is_finite() { v(k, c) } else { 0.0 };
    let sums: Vec<f64> = (0..m.cats.len())
        .map(|c| (0..m.names.len()).map(|k| v(k, c)).sum())
        .collect();
    let all: f64 = sums.iter().sum();
    if all <= 0.0 {
        return Err("a Marimekko chart needs values above zero".into());
    }
    let room = head(sc, s, &named(s, &m.names));
    let f = frame(sc, s, room, Dom::Num(0.0, 100.0), Dom::Num(0.0, 100.0));
    let th = sc.theme.clone();
    let mut x = 0.0;
    for (c, sum) in sums.iter().enumerate().filter(|(_, s)| **s > 0.0) {
        let w = sum / all * 100.0;
        let mut y = 0.0;
        for k in 0..m.names.len() {
            let h = v(k, c) / sum * 100.0;
            let (p, q) = (f.at(x, y), f.at(x + w, y + h));
            let tip = format!(
                "{}, {}\n{} ({}% of {}, {}% of all)",
                m.cats[c],
                m.names[k],
                fmt(v(k, c)),
                fmt(h),
                m.cats[c],
                fmt(v(k, c) / all * 100.0)
            );
            sc.shape(
                &[vec![p, (q.0, p.1), q, (p.0, q.1)]],
                s.color(k),
                Some(th.bg),
                tip,
            );
            y += h;
        }
        let (a, b) = (f.x.at(x), f.x.at(x + w));
        let top = f.y.at(100.0) + 10.0;
        sc.label(
            ((a + b) / 2.0, top),
            fit(&m.cats[c], 11.0, b - a - 6.0),
            11.0,
            Align::Center,
            s.color(m.names.len() - 1).ink(),
            true,
        );
        x += w;
    }
    Ok(())
}
