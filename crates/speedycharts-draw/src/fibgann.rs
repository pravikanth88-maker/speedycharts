//! Fibonacci and Gann tools beyond the retracement and extension.

use crate::geometry::{Align, Ctx, Ink, Prim, extend, outline, rect, rgb_of};
use crate::model::{Drawing, Kind, LineStyle};

const RATIOS: [f64; 8] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.618];
const SPEED: [f64; 7] = [0.0, 0.25, 0.382, 0.5, 0.618, 0.75, 1.0];
const ARCS: [f64; 6] = [0.236, 0.382, 0.5, 0.618, 0.786, 1.0];
const TIME: [f64; 10] = [0.0, 0.382, 0.618, 1.0, 1.382, 1.618, 2.0, 2.618, 3.0, 4.236];
const ZONES: [f64; 11] = [0.0, 1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 34.0, 55.0, 89.0];
const GANN_BOX: [f64; 7] = [0.0, 0.25, 0.382, 0.5, 0.618, 0.75, 1.0];
/// Gann fan angles, as (time units, price units) per step of the 1×1.
const GANN_FAN: [(f64, f64, &str); 9] = [
    (8.0, 1.0, "1×8"),
    (4.0, 1.0, "1×4"),
    (3.0, 1.0, "1×3"),
    (2.0, 1.0, "1×2"),
    (1.0, 1.0, "1×1"),
    (1.0, 2.0, "2×1"),
    (1.0, 3.0, "3×1"),
    (1.0, 4.0, "4×1"),
    (1.0, 8.0, "8×1"),
];
const PHI: f64 = 1.618_033_988_749_895;

/// The drawing's own levels if it has any, else `defaults`.
fn levels(d: &Drawing, defaults: &[f64]) -> Vec<(f64, Option<[f32; 3]>)> {
    if d.params.levels.is_empty() {
        defaults.iter().map(|&l| (l, None)).collect()
    } else {
        d.params
            .levels
            .iter()
            .filter(|l| l.enabled)
            .map(|l| (l.value, l.color.as_deref().map(rgb_of)))
            .collect()
    }
}

fn level_line(c: &Ctx, out: &mut Vec<Prim>, a: [f64; 2], b: [f64; 2], rgb: Option<[f32; 3]>) {
    match rgb {
        Some(rgb) => out.push(Prim::Stroke {
            pts: vec![a, b],
            width: None,
            alpha: 1.0,
            rgb: Some(rgb),
        }),
        None => c.line(out, a, b),
    }
}

fn small(out: &mut Vec<Prim>, c: &Ctx, p: [f64; 2], text: String, align: Align) {
    out.push(Prim::Label {
        p,
        text,
        align,
        ink: Ink::Drawing,
        bg: None,
        font: c.font,
    });
}

fn ray(
    c: &Ctx,
    out: &mut Vec<Prim>,
    from: [f64; 2],
    through: [f64; 2],
    rgb: Option<[f32; 3]>,
) -> [f64; 2] {
    let (a, b) = extend(from, through, false, true, c.v.size());
    level_line(c, out, a, b, rgb);
    b
}

fn arc(
    out: &mut Vec<Prim>,
    c: &Ctx,
    center: [f64; 2],
    r: [f64; 2],
    from: f64,
    to: f64,
    rgb: Option<[f32; 3]>,
) {
    let n = ((to - from).abs() * r[0].max(r[1]) / 6.0).clamp(8.0, 160.0) as usize;
    let pts: Vec<[f64; 2]> = (0..=n)
        .map(|i| {
            let t = from + (to - from) * i as f64 / n as f64;
            [center[0] + r[0] * t.cos(), center[1] + r[1] * t.sin()]
        })
        .collect();
    match rgb {
        Some(rgb) => out.push(Prim::Stroke {
            pts,
            width: None,
            alpha: 1.0,
            rgb: Some(rgb),
        }),
        None => {
            for w in pts.windows(2) {
                c.line(out, w[0], w[1]);
            }
        }
    }
}

fn vertical(c: &Ctx, out: &mut Vec<Prim>, x: f64, label: String, rgb: Option<[f32; 3]>) {
    let h = c.v.size()[1];
    level_line(c, out, [x, 0.0], [x, h], rgb);
    small(out, c, [x + 4.0, 12.0], label, Align::Left);
}

fn trim(l: f64) -> String {
    let s = format!("{l:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Gann square fixed: keep its second corner at the stored price-per-bar ratio, or
/// (while placing, or for one without a ratio) make it square on screen and store it.
pub(crate) fn constrain(d: &mut Drawing, v: &dyn crate::geometry::View, creating: bool) {
    if d.kind != Kind::GannSquareFixed || d.points.len() != 2 {
        return;
    }
    let (a, b) = (d.points[0], d.points[1]);
    let bars = v.index_of(b.time) - v.index_of(a.time);
    if creating || d.params.ratio.is_none() {
        let (pa, pb) = (v.to_screen(a), v.to_screen(b));
        let side = (pb[0] - pa[0]).abs();
        let y = pa[1] + side * if pb[1] >= pa[1] { 1.0 } else { -1.0 };
        let price = v.screen_anchor([pb[0], y]).price;
        d.points[1].price = price;
        if bars.abs() > 1e-9 {
            d.params.ratio = Some((price - a.price).abs() / bars.abs());
        }
    } else if let Some(r) = d.params.ratio {
        let sign = if b.price >= a.price { 1.0 } else { -1.0 };
        d.points[1].price = a.price + sign * r * bars.abs();
    }
}

/// Primitives of the tools in this module; false for any other kind.
pub(crate) fn prims(c: &Ctx, p: &[[f64; 2]], out: &mut Vec<Prim>) -> bool {
    let d = c.d;
    let size = c.v.size();
    match d.kind {
        Kind::FibChannel => {
            let (a, b, q) = (p[0], p[1], p[2]);
            let dx = b[0] - a[0];
            let on = if dx.abs() < 1e-9 {
                a[1]
            } else {
                a[1] + (b[1] - a[1]) * (q[0] - a[0]) / dx
            };
            let off = q[1] - on;
            let (a, b) = extend(a, b, d.params.extend_left, d.params.extend_right, size);
            let lv = levels(d, &RATIOS);
            for w in lv.windows(2) {
                let (o0, o1) = (off * w[0].0, off * w[1].0);
                c.fill(
                    out,
                    vec![
                        [a[0], a[1] + o0],
                        [b[0], b[1] + o0],
                        [b[0], b[1] + o1],
                        [a[0], a[1] + o1],
                    ],
                    0.05,
                );
            }
            for (l, rgb) in lv {
                let o = off * l;
                level_line(c, out, [a[0], a[1] + o], [b[0], b[1] + o], rgb);
                small(out, c, [a[0] - 4.0, a[1] + o], trim(l), Align::Right);
            }
        }
        Kind::FibTimeZone => {
            let step = p[1][0] - p[0][0];
            for (l, rgb) in levels(d, &ZONES) {
                let x = p[0][0] + step * l;
                if step.abs() > 1e-6 && (x < -10.0 || x > size[0] + 10.0) {
                    continue;
                }
                vertical(c, out, x, trim(l), rgb);
            }
        }
        Kind::TrendFibTime => {
            let step = p[1][0] - p[0][0];
            for (l, rgb) in levels(d, &TIME) {
                let x = p[2][0] + step * l;
                if x < -10.0 || x > size[0] + 10.0 {
                    continue;
                }
                vertical(c, out, x, trim(l), rgb);
            }
            for w in p.windows(2) {
                out.push(Prim::Line {
                    a: w[0],
                    b: w[1],
                    style: LineStyle::Dashed,
                });
            }
        }
        Kind::FibSpeedFan => {
            let (a, b) = (p[0], p[1]);
            outline(out, &rect(a, b), LineStyle::Dotted);
            for (l, rgb) in levels(d, &SPEED) {
                let price_pt = [b[0], a[1] + (b[1] - a[1]) * l];
                let time_pt = [a[0] + (b[0] - a[0]) * l, b[1]];
                ray(c, out, a, price_pt, rgb);
                small(out, c, [b[0] + 4.0, price_pt[1]], trim(l), Align::Left);
                if l > 0.0 && l < 1.0 {
                    ray(c, out, a, time_pt, rgb);
                }
            }
        }
        Kind::FibCircles => {
            let r = crate::geometry::dist(p[0], p[1]);
            for (l, rgb) in levels(d, &ARCS) {
                let rr = r * l;
                arc(out, c, p[0], [rr, rr], 0.0, std::f64::consts::TAU, rgb);
                small(out, c, [p[0][0] + rr + 3.0, p[0][1]], trim(l), Align::Left);
            }
        }
        Kind::FibSpeedArcs => {
            let (a, b) = (p[0], p[1]);
            let r = crate::geometry::dist(a, b);
            // Half circles around the second point, opening away from the first.
            let toward = (a[1] - b[1]).atan2(a[0] - b[0]);
            for (l, rgb) in levels(d, &ARCS) {
                let rr = r * l;
                arc(
                    out,
                    c,
                    b,
                    [rr, rr],
                    toward - std::f64::consts::FRAC_PI_2,
                    toward + std::f64::consts::FRAC_PI_2,
                    rgb,
                );
                let lp = [b[0] + rr * toward.cos(), b[1] + rr * toward.sin()];
                small(out, c, [lp[0] + 3.0, lp[1]], trim(l), Align::Left);
            }
            out.push(Prim::Line {
                a,
                b,
                style: LineStyle::Dashed,
            });
        }
        Kind::FibSpiral => {
            // A golden spiral through the second point, turning around the first.
            let (a, b) = (p[0], p[1]);
            let r0 = crate::geometry::dist(a, b).max(1.0);
            let t0 = (b[1] - a[1]).atan2(b[0] - a[0]);
            let k = PHI.ln() / std::f64::consts::FRAC_PI_2;
            let max_r = size[0].hypot(size[1]) * 1.5;
            let mut pts = Vec::new();
            let mut t = -6.0 * std::f64::consts::PI;
            while t <= 4.0 * std::f64::consts::PI {
                let r = r0 * (k * t).exp();
                if r > max_r {
                    break;
                }
                if r > 0.5 {
                    pts.push([a[0] + r * (t0 + t).cos(), a[1] + r * (t0 + t).sin()]);
                }
                t += 0.05;
            }
            for w in pts.windows(2) {
                c.line(out, w[0], w[1]);
            }
            out.push(Prim::Line {
                a,
                b,
                style: LineStyle::Dashed,
            });
        }
        Kind::FibWedge => {
            let (a, b, q) = (p[0], p[1], p[2]);
            let r = crate::geometry::dist(a, b);
            let (t1, mut t2) = (
                (b[1] - a[1]).atan2(b[0] - a[0]),
                (q[1] - a[1]).atan2(q[0] - a[0]),
            );
            // The shorter way round.
            while t2 - t1 > std::f64::consts::PI {
                t2 -= std::f64::consts::TAU;
            }
            while t1 - t2 > std::f64::consts::PI {
                t2 += std::f64::consts::TAU;
            }
            c.line(out, a, b);
            c.line(out, a, [a[0] + r * t2.cos(), a[1] + r * t2.sin()]);
            for (l, rgb) in levels(d, &ARCS) {
                arc(out, c, a, [r * l, r * l], t1, t2, rgb);
                let lp = [a[0] + r * l * t1.cos(), a[1] + r * l * t1.sin()];
                small(out, c, [lp[0] + 3.0, lp[1] - 8.0], trim(l), Align::Left);
            }
        }
        Kind::Pitchfan => {
            let (a, b, q) = (p[0], p[1], p[2]);
            for (l, rgb) in levels(d, &[0.0, 0.382, 0.5, 0.618, 1.0]) {
                let t = [b[0] + (q[0] - b[0]) * l, b[1] + (q[1] - b[1]) * l];
                ray(c, out, a, t, rgb);
                small(out, c, [t[0] + 4.0, t[1]], trim(l), Align::Left);
            }
            out.push(Prim::Line {
                a: b,
                b: q,
                style: LineStyle::Dashed,
            });
        }
        Kind::GannBox | Kind::GannSquare | Kind::GannSquareFixed => {
            let (a, b) = (p[0], p[1]);
            let r = rect(a, b);
            c.fill(out, r.clone(), 0.06);
            outline(out, &r, c.style);
            let fr = levels(d, &GANN_BOX);
            for &(l, rgb) in &fr {
                if l <= 0.0 || l >= 1.0 {
                    continue;
                }
                let x = a[0] + (b[0] - a[0]) * l;
                let y = a[1] + (b[1] - a[1]) * l;
                level_line(c, out, [x, a[1]], [x, b[1]], rgb);
                level_line(c, out, [a[0], y], [b[0], y], rgb);
                small(out, c, [x, b[1].max(a[1]) + 10.0], trim(l), Align::Center);
                small(out, c, [a[0].min(b[0]) - 4.0, y], trim(l), Align::Right);
            }
            // Both diagonals; the squares also get the arcs of their side.
            out.push(Prim::Line {
                a,
                b,
                style: LineStyle::Dashed,
            });
            out.push(Prim::Line {
                a: [a[0], b[1]],
                b: [b[0], a[1]],
                style: LineStyle::Dashed,
            });
            if d.kind != Kind::GannBox {
                let (w, h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
                let sx = (b[0] - a[0]).signum();
                let sy = (b[1] - a[1]).signum();
                let start = if sy < 0.0 {
                    -std::f64::consts::FRAC_PI_2
                } else {
                    0.0
                };
                let (from, to) = if sx > 0.0 {
                    (start, start + std::f64::consts::FRAC_PI_2)
                } else {
                    (
                        start + std::f64::consts::PI,
                        start + std::f64::consts::FRAC_PI_2 * 3.0,
                    )
                };
                let (from, to) = if sx * sy < 0.0 {
                    (from.min(to), from.max(to))
                } else {
                    (from, to)
                };
                for k in [0.5, 1.0] {
                    arc(out, c, a, [w * k, h * k], from, to, None);
                }
                // Angle lines from the first corner to the far side's halves and thirds.
                for f in [1.0 / 3.0, 0.5, 2.0 / 3.0] {
                    out.push(Prim::Line {
                        a,
                        b: [b[0], a[1] + (b[1] - a[1]) * f],
                        style: LineStyle::Dotted,
                    });
                    out.push(Prim::Line {
                        a,
                        b: [a[0] + (b[0] - a[0]) * f, b[1]],
                        style: LineStyle::Dotted,
                    });
                }
            }
            let pa = d.points[0];
            let pb = d.points[1];
            let bars = (c.v.index_of(pb.time) - c.v.index_of(pa.time))
                .abs()
                .round();
            small(
                out,
                c,
                [a[0].max(b[0]) + 4.0, a[1].min(b[1]) + 2.0],
                format!("{} · {bars} bars", c.change(pa.price, pb.price)),
                Align::Left,
            );
        }
        Kind::GannFan => {
            let (a, b) = (p[0], p[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            if dx.abs() < 1e-9 && dy.abs() < 1e-9 {
                return true;
            }
            for (tx, py, name) in GANN_FAN {
                // The 1×1 runs through the second point; 1×N takes N times as long.
                let dir = [dx * tx, dy * py];
                let end = ray(c, out, a, [a[0] + dir[0], a[1] + dir[1]], None);
                let lab = if end[0] > size[0] || end[0] < 0.0 || end[1] < 0.0 || end[1] > size[1] {
                    let k = 0.92;
                    [a[0] + (end[0] - a[0]) * k, a[1] + (end[1] - a[1]) * k]
                } else {
                    end
                };
                small(out, c, lab, name.to_string(), Align::Center);
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use crate::editor::{Editor, Tool};
    use crate::geometry::tests::{Flat, drawing};
    use crate::geometry::{Prim, View, prims};
    use crate::model::Kind;

    #[test]
    fn gann_square_fixed_keeps_its_aspect() {
        let mut e = Editor::default();
        e.set_tool(Tool::Draw(Kind::GannSquareFixed));
        for p in [[100.0, 100.0], [200.0, 300.0]] {
            e.pointer_down(&Flat, None, p);
            e.pointer_up(&Flat, None, p);
        }
        let d = &e.doc.drawings[0];
        // Square on screen when placed: 100 px wide, so 100 px tall.
        assert_eq!(Flat.to_screen(d.points[1]), [200.0, 200.0]);
        assert!((d.params.ratio.unwrap() - 10.0).abs() < 1e-9);
        // Dragged twice as wide: twice as tall, at the same price per bar.
        e.selected = Some(d.id);
        e.pointer_down(&Flat, None, [200.0, 200.0]);
        e.pointer_move(&Flat, None, [300.0, 120.0]);
        e.pointer_up(&Flat, None, [300.0, 120.0]);
        let d = &e.doc.drawings[0];
        let q = Flat.to_screen(d.points[1]);
        assert!(
            (q[0] - 300.0).abs() < 1e-6 && (q[1] - 300.0).abs() < 1e-6,
            "{q:?}"
        );
    }

    #[test]
    fn fib_time_zones_follow_the_sequence() {
        let d = drawing(1, Kind::FibTimeZone, &[(100.0, 200.0), (150.0, 200.0)]);
        let mut out = Vec::new();
        prims(&d, &Flat, &mut out);
        let xs: Vec<f64> = out
            .iter()
            .filter_map(|p| match p {
                Prim::Line { a, .. } => Some(a[0]),
                _ => None,
            })
            .collect();
        // 0, 1, 2, 3, 5, 8, 13 spans of 50 px from x = 100 (13 → 750; 21 is off the plot).
        assert_eq!(xs, vec![100.0, 150.0, 200.0, 250.0, 350.0, 500.0, 750.0]);
    }
}
