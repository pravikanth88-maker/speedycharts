//! Channels, pitchforks and drawings computed from the bars: regression trend,
//! anchored VWAP and volume profiles.

use crate::geometry::{Align, BarSlice, Ctx, Ink, Prim, RED, extend, outline, rect, rgb_of};
use crate::model::{Anchor, Kind, LineStyle};

/// Extend a→a+dir forward to the plot edge.
fn forward(a: [f64; 2], dir: [f64; 2], size: [f64; 2]) -> [f64; 2] {
    extend(a, [a[0] + dir[0], a[1] + dir[1]], false, true, size).1
}

fn mid(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// Primitives of the tools in this module; false for any other kind.
pub(crate) fn prims(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) -> bool {
    let d = c.d;
    let size = c.v.size();
    match d.kind {
        Kind::FlatChannel => {
            let (a, b) = extend(
                p[0],
                p[1],
                d.params.extend_left,
                d.params.extend_right,
                size,
            );
            let y = p[2][1];
            let quad = vec![a, b, [b[0], y], [a[0], y]];
            c.fill(out, quad, 0.12);
            c.line(out, a, b);
            c.line(out, [a[0], y], [b[0], y]);
        }
        Kind::DisjointChannel => {
            let (a, b, q) = (p[0], p[1], p[2]);
            let slope = if (b[0] - a[0]).abs() > 1e-9 {
                (b[1] - a[1]) / (b[0] - a[0])
            } else {
                0.0
            };
            let y2 = |x: f64| q[1] - slope * (x - q[0]);
            let (a2, b2) = ([a[0], y2(a[0])], [b[0], y2(b[0])]);
            // Fill only while the sides do not cross.
            if (a2[1] - a[1]).signum() == (b2[1] - b[1]).signum() {
                c.fill(out, vec![a, b, b2, a2], 0.12);
            }
            c.line(out, a, b);
            c.line(out, a2, b2);
        }
        Kind::Pitchfork
        | Kind::SchiffPitchfork
        | Kind::ModifiedSchiffPitchfork
        | Kind::InsidePitchfork => {
            let (a, b, q) = (p[0], p[1], p[2]);
            let m = mid(b, q);
            let pivot = match d.kind {
                Kind::SchiffPitchfork => mid(a, b),
                Kind::ModifiedSchiffPitchfork => [(a[0] + b[0]) / 2.0, a[1]],
                _ => a,
            };
            let dir = [m[0] - pivot[0], m[1] - pivot[1]];
            if dir[0].abs() < 1e-9 && dir[1].abs() < 1e-9 {
                c.line(out, b, q);
                return true;
            }
            let (pb, pq) = if d.kind == Kind::InsidePitchfork {
                (mid(b, m), mid(q, m))
            } else {
                (b, q)
            };
            let (eb, eq, em) = (
                forward(pb, dir, size),
                forward(pq, dir, size),
                forward(pivot, dir, size),
            );
            c.fill(out, vec![pb, eb, eq, pq], 0.1);
            c.line(out, pivot, em);
            c.line(out, pb, eb);
            c.line(out, pq, eq);
            c.line(out, b, q);
            if pivot != a {
                out.push(Prim::Line {
                    a,
                    b: pivot,
                    style: LineStyle::Dotted,
                });
            }
        }
        Kind::RegressionTrend => regression(c, p, out),
        Kind::AnchoredVwap => vwap(c, p, out),
        Kind::FixedRangeVolumeProfile | Kind::AnchoredVolumeProfile => profile(c, p, out),
        _ => return false,
    }
    true
}

/// The bars between the drawing's first anchor and its second (or the last bar).
fn bars_from<'a>(c: &'a Ctx, to_end: bool) -> Option<BarSlice<'a>> {
    let pts = &c.d.points;
    let (t0, t1) = if to_end || pts.len() < 2 {
        (pts[0].time, f64::INFINITY)
    } else {
        (pts[0].time.min(pts[1].time), pts[0].time.max(pts[1].time))
    };
    // The anchor bar counts from its open, even when the anchor sits inside it.
    c.v.bars_in(t0 - 1e-6, t1).filter(|b| !b.is_empty())
}

/// Least-squares fit of y on x: (intercept, slope, residual σ, R²).
pub(crate) fn fit(xs: &[f64], ys: &[f64]) -> Option<(f64, f64, f64, f64)> {
    let n = xs.len() as f64;
    if xs.len() < 2 {
        return None;
    }
    let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(ys) {
        sxx += (x - mx) * (x - mx);
        sxy += (x - mx) * (y - my);
        syy += (y - my) * (y - my);
    }
    if sxx <= 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    let icpt = my - slope * mx;
    let sse: f64 = xs
        .iter()
        .zip(ys)
        .map(|(x, y)| (y - icpt - slope * x).powi(2))
        .sum();
    let r2 = if syy > 0.0 { 1.0 - sse / syy } else { 1.0 };
    Some((icpt, slope, (sse / n).sqrt(), r2))
}

fn regression(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    let d = c.d;
    let Some(b) = bars_from(c, false) else {
        out.push(Prim::Line {
            a: p[0],
            b: p[1],
            style: LineStyle::Dashed,
        });
        return;
    };
    let xs: Vec<f64> = b.time.iter().map(|&t| c.v.index_of(t as f64)).collect();
    let Some((icpt, slope, sd, r2)) = fit(&xs, b.close) else {
        out.push(Prim::Line {
            a: p[0],
            b: p[1],
            style: LineStyle::Dashed,
        });
        return;
    };
    let k = d.params.std_dev.unwrap_or(2.0);
    let (i0, i1) = (xs[0], xs[xs.len() - 1]);
    let t_end = if d.params.extend_right {
        // To the right edge: the time under it.
        c.v.screen_anchor([c.v.size()[0], 0.0]).time
    } else {
        b.time[b.len() - 1] as f64
    };
    let i_end = c.v.index_of(t_end).max(i1);
    let at = |i: f64, off: f64| {
        c.v.to_screen(Anchor {
            time: b.time[0] as f64,
            price: icpt + slope * i + off,
        })[1]
    };
    let x_of = |i: f64| {
        c.v.to_screen(Anchor {
            time: b.time[0] as f64,
            price: 0.0,
        })[0]
            + (i - i0) * px_per_bar(c, &b)
    };
    let lines = [
        (0.0, LineStyle::Solid),
        (k * sd, c.style),
        (-k * sd, c.style),
    ];
    let (x0, x1) = (x_of(i0), x_of(i_end));
    let (up0, up1, dn0, dn1) = (
        at(i0, k * sd),
        at(i_end, k * sd),
        at(i0, -k * sd),
        at(i_end, -k * sd),
    );
    c.fill(out, vec![[x0, up0], [x1, up1], [x1, dn1], [x0, dn0]], 0.08);
    for (off, style) in lines {
        out.push(Prim::Line {
            a: [x0, at(i0, off)],
            b: [x1, at(i_end, off)],
            style,
        });
    }
    c.label(
        out,
        [x1 + 6.0, at(i_end, 0.0)],
        format!("R² {r2:.2} · ±{k}σ"),
        Align::Left,
        None,
    );
}

/// Screen pixels per bar, from two bars of the slice (or the view's scale).
fn px_per_bar(c: &Ctx, b: &BarSlice) -> f64 {
    let n = b.len();
    let a = c.v.to_screen(Anchor {
        time: b.time[0] as f64,
        price: 0.0,
    })[0];
    if n >= 2 {
        let z = c.v.to_screen(Anchor {
            time: b.time[n - 1] as f64,
            price: 0.0,
        })[0];
        let di = c.v.index_of(b.time[n - 1] as f64) - c.v.index_of(b.time[0] as f64);
        if di > 0.0 {
            return (z - a) / di;
        }
    }
    8.0
}

fn vwap(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    let d = c.d;
    let Some(b) = bars_from(c, true) else {
        c.label(out, p[0], "VWAP: no bars".into(), Align::Left, None);
        return;
    };
    let w = c.v.size()[0];
    let bands = &d.params.bands;
    let mut lines: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 1 + 2 * bands.len()];
    let (mut pv, mut v, mut pv2) = (0.0, 0.0, 0.0);
    let mut last = None;
    for i in 0..b.len() {
        let tp = (b.high[i] + b.low[i] + b.close[i]) / 3.0;
        let vol = b.volume[i].max(0.0);
        pv += tp * vol;
        pv2 += tp * tp * vol;
        v += vol;
        if v <= 0.0 {
            continue;
        }
        let mean = pv / v;
        let sd = (pv2 / v - mean * mean).max(0.0).sqrt();
        let t = b.time[i] as f64;
        let x = c.v.to_screen(Anchor {
            time: t,
            price: mean,
        })[0];
        if x < -40.0 || x > w + 40.0 {
            continue;
        }
        let mut push = |k: usize, price: f64| {
            let s = c.v.to_screen(Anchor { time: t, price });
            lines[k].push(s);
        };
        push(0, mean);
        for (j, &m) in bands.iter().enumerate() {
            push(1 + 2 * j, mean + m * sd);
            push(2 + 2 * j, mean - m * sd);
        }
        last = Some((x, mean));
    }
    for (k, pts) in lines.into_iter().enumerate() {
        if pts.len() < 2 {
            continue;
        }
        if k == 0 {
            out.push(Prim::Stroke {
                pts,
                width: None,
                alpha: 1.0,
                rgb: None,
            });
        } else {
            for s in pts.windows(2) {
                out.push(Prim::Line {
                    a: s[0],
                    b: s[1],
                    style: LineStyle::Dashed,
                });
            }
        }
    }
    // A short tick at the anchor, and the value at the right end.
    out.push(Prim::Line {
        a: [p[0][0], p[0][1] - 8.0],
        b: [p[0][0], p[0][1] + 8.0],
        style: LineStyle::Solid,
    });
    if let Some((x, mean)) = last {
        let y = c.v.to_screen(Anchor {
            time: b.time[b.len() - 1] as f64,
            price: mean,
        })[1];
        c.label(
            out,
            [x + 6.0, y],
            format!("VWAP {}", c.price(mean)),
            Align::Left,
            None,
        );
    }
}

/// Volume at price: rows from the lowest low to the highest high, each bar's volume
/// spread evenly over its range. Returns (low, row height, volumes).
pub(crate) fn volume_by_price(b: &BarSlice, rows: usize) -> Option<(f64, f64, Vec<f64>)> {
    let lo = b.low.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = b.high.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !lo.is_finite() || !hi.is_finite() || rows == 0 {
        return None;
    }
    let step = if hi > lo {
        (hi - lo) / rows as f64
    } else {
        1.0
    };
    let mut vol = vec![0.0; rows];
    for i in 0..b.len() {
        let (l, h, v) = (b.low[i], b.high[i], b.volume[i].max(0.0));
        if v == 0.0 {
            continue;
        }
        let r0 = (((l - lo) / step).floor() as usize).min(rows - 1);
        let r1 = (((h - lo) / step).floor() as usize).min(rows - 1);
        if h <= l || r0 == r1 {
            vol[r0] += v;
            continue;
        }
        for (r, cell) in vol.iter_mut().enumerate().take(r1 + 1).skip(r0) {
            let (a, z) = (lo + r as f64 * step, lo + (r + 1) as f64 * step);
            let overlap = (z.min(h) - a.max(l)).max(0.0);
            *cell += v * overlap / (h - l);
        }
    }
    Some((lo, step, vol))
}

/// Point of control and the value area (rows `lo..=hi`) holding `share` of the volume.
pub(crate) fn value_area(vol: &[f64], share: f64) -> (usize, usize, usize) {
    let poc = vol
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i);
    let total: f64 = vol.iter().sum();
    let (mut lo, mut hi, mut sum) = (poc, poc, vol.get(poc).copied().unwrap_or(0.0));
    while sum < total * share && (lo > 0 || hi + 1 < vol.len()) {
        let below = if lo > 0 { vol[lo - 1] } else { -1.0 };
        let above = if hi + 1 < vol.len() {
            vol[hi + 1]
        } else {
            -1.0
        };
        if above >= below {
            hi += 1;
            sum += above;
        } else {
            lo -= 1;
            sum += below;
        }
    }
    (poc, lo, hi)
}

fn profile(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    let d = c.d;
    let anchored = d.kind == Kind::AnchoredVolumeProfile;
    let Some(b) = bars_from(c, anchored) else {
        c.label(
            out,
            p[0],
            "Volume profile: no bars".into(),
            Align::Left,
            None,
        );
        return;
    };
    let rows = if d.params.rows == 0 {
        24
    } else {
        d.params.rows.clamp(4, 400) as usize
    };
    let Some((lo, step, vol)) = volume_by_price(&b, rows) else {
        return;
    };
    let (poc, va_lo, va_hi) = value_area(&vol, d.params.value_area.unwrap_or(0.7).clamp(0.1, 1.0));
    let t0 = b.time[0] as f64;
    let t1 = b.time[b.len() - 1] as f64;
    let x0 = c.v.to_screen(Anchor {
        time: t0,
        price: lo,
    })[0];
    let x1 = c.v.to_screen(Anchor {
        time: t1,
        price: lo,
    })[0];
    let span = (x1 - x0).abs().max(30.0);
    let width = (span * 0.6).clamp(40.0, 320.0);
    let max = vol.iter().copied().fold(0.0, f64::max).max(1e-12);
    let mean = vol.iter().sum::<f64>() / vol.len() as f64;
    let y = |price: f64| c.v.to_screen(Anchor { time: t0, price })[1];
    for (r, &v) in vol.iter().enumerate() {
        if v <= 0.0 {
            continue;
        }
        let (ya, yb) = (y(lo + r as f64 * step), y(lo + (r + 1) as f64 * step));
        let gap = ((ya - yb).abs() * 0.12).min(1.5);
        let (top, bot) = (ya.min(yb) + gap, ya.max(yb) - gap);
        let len = width * v / max;
        // Value area rows stronger; high-volume nodes stronger still.
        let local_peak = (r == 0 || vol[r - 1] <= v) && (r + 1 == vol.len() || vol[r + 1] <= v);
        let alpha = if r == poc {
            0.75
        } else if (va_lo..=va_hi).contains(&r) {
            if local_peak && v > 1.3 * mean {
                0.55
            } else {
                0.38
            }
        } else {
            0.16
        };
        out.push(Prim::Fill {
            pts: rect([x0, top], [x0 + len, bot]),
            alpha,
            rgb: (r == poc).then(|| rgb_of(RED)),
        });
    }
    let row_mid = |r: usize| lo + (r as f64 + 0.5) * step;
    let (right, label_x) = if anchored {
        (x0 + width, x0 + width + 6.0)
    } else {
        (x1.max(x0 + width), x1.max(x0 + width) + 6.0)
    };
    for (name, price, style) in [
        ("POC", row_mid(poc), LineStyle::Solid),
        ("VAH", lo + (va_hi + 1) as f64 * step, LineStyle::Dashed),
        ("VAL", lo + va_lo as f64 * step, LineStyle::Dashed),
    ] {
        let yy = y(price);
        out.push(Prim::Line {
            a: [x0, yy],
            b: [right, yy],
            style,
        });
        out.push(Prim::Label {
            p: [label_x, yy],
            text: format!("{name} {}", c.price(price)),
            align: Align::Left,
            ink: Ink::Drawing,
            bg: None,
            font: c.font,
        });
    }
    if !anchored {
        outline(
            out,
            &rect([x0, y(lo)], [x1, y(lo + step * rows as f64)]),
            LineStyle::Dotted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_and_value_area() {
        let xs = [0.0, 1.0, 2.0, 3.0];
        let (a, b, sd, r2) = fit(&xs, &[1.0, 3.0, 5.0, 7.0]).unwrap();
        assert!(
            (a - 1.0).abs() < 1e-12
                && (b - 2.0).abs() < 1e-12
                && sd < 1e-12
                && (r2 - 1.0).abs() < 1e-12
        );
        // Rows 10, 20, 60, 30, 5: POC row 2, 70% = 87.5 → rows 2 and 3 (90).
        let (poc, lo, hi) = value_area(&[10.0, 20.0, 60.0, 30.0, 5.0], 0.7);
        assert_eq!((poc, lo, hi), (2, 2, 3));
    }

    #[test]
    fn volume_is_spread_over_each_bar_range() {
        let t = [0i64, 60];
        let b = BarSlice {
            time: &t,
            open: &[10.0, 12.0],
            high: &[12.0, 14.0],
            low: &[10.0, 12.0],
            close: &[11.0, 13.0],
            volume: &[100.0, 50.0],
        };
        let (lo, step, vol) = volume_by_price(&b, 4).unwrap();
        assert_eq!((lo, step), (10.0, 1.0));
        assert_eq!(vol, vec![50.0, 50.0, 25.0, 25.0]);
    }
}

#[cfg(test)]
mod view_tests {
    use crate::geometry::tests::{Flat, drawing};
    use crate::geometry::{BarSlice, Prim, View, prims};
    use crate::model::{Anchor, Kind};

    /// `Flat` with 100 one-minute bars rising one unit a bar from 200.
    struct Data {
        time: Vec<i64>,
        close: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        vol: Vec<f64>,
    }

    impl Data {
        fn new() -> Self {
            let time: Vec<i64> = (0..100).map(|i| i * 60).collect();
            let close: Vec<f64> = (0..100).map(|i| 200.0 + i as f64).collect();
            Self {
                high: close.iter().map(|c| c + 1.0).collect(),
                low: close.iter().map(|c| c - 1.0).collect(),
                vol: vec![10.0; 100],
                time,
                close,
            }
        }
    }

    impl View for Data {
        fn to_screen(&self, a: Anchor) -> [f64; 2] {
            Flat.to_screen(a)
        }
        fn screen_anchor(&self, p: [f64; 2]) -> Anchor {
            Flat.screen_anchor(p)
        }
        fn index_of(&self, t: f64) -> f64 {
            Flat.index_of(t)
        }
        fn size(&self) -> [f64; 2] {
            Flat.size()
        }
        fn chart_of(&self, a: Anchor) -> [f64; 2] {
            Flat.chart_of(a)
        }
        fn chart_at(&self, p: [f64; 2]) -> [f64; 2] {
            Flat.chart_at(p)
        }
        fn price_text(&self, p: f64) -> String {
            Flat.price_text(p)
        }
        fn bars_in(&self, t0: f64, t1: f64) -> Option<BarSlice<'_>> {
            let i = self.time.partition_point(|&t| (t as f64) < t0);
            let j = self.time.partition_point(|&t| (t as f64) <= t1).max(i);
            Some(BarSlice {
                time: &self.time[i..j],
                open: &self.close[i..j],
                high: &self.high[i..j],
                low: &self.low[i..j],
                close: &self.close[i..j],
                volume: &self.vol[i..j],
            })
        }
    }

    fn labels(out: &[Prim]) -> Vec<String> {
        out.iter()
            .filter_map(|p| match p {
                Prim::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn regression_vwap_and_profile_read_the_bars() {
        let v = Data::new();
        // Bars 10..=50 (x = index * 10 on Flat).
        let d = drawing(1, Kind::RegressionTrend, &[(100.0, 300.0), (500.0, 300.0)]);
        let mut out = Vec::new();
        prims(&d, &v, &mut out);
        assert_eq!(labels(&out), vec!["R² 1.00 · ±2σ".to_string()]);
        // The centre line runs along the closes: bar 10 closes at 210 (y = 290).
        let Some(Prim::Line { a, b, .. }) = out.iter().find(|p| matches!(p, Prim::Line { .. }))
        else {
            panic!()
        };
        assert!(
            (a[1] - 290.0).abs() < 1e-6 && (b[1] - 250.0).abs() < 1e-6,
            "{a:?} {b:?}"
        );

        // VWAP from bar 70; the label shows it at the last bar on screen (84, x = 840):
        // typical prices 270..284 with equal volume → 277.
        let d = drawing(2, Kind::AnchoredVwap, &[(700.0, 300.0)]);
        out.clear();
        prims(&d, &v, &mut out);
        assert!(
            labels(&out).iter().any(|t| t == "VWAP 277.00"),
            "{:?}",
            labels(&out)
        );

        // Profile of bars 0..=9: 199..210, even volume; POC somewhere inside.
        let d = drawing(
            3,
            Kind::FixedRangeVolumeProfile,
            &[(0.0, 300.0), (90.0, 300.0)],
        );
        out.clear();
        prims(&d, &v, &mut out);
        let l = labels(&out);
        assert!(
            l.iter().any(|t| t.starts_with("POC ")) && l.iter().any(|t| t.starts_with("VAH ")),
            "{l:?}"
        );
        let rows = out
            .iter()
            .filter(|p| matches!(p, Prim::Fill { .. }))
            .count();
        assert_eq!(rows, 24);
    }
}
