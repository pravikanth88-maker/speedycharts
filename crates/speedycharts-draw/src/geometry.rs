//! Each drawing as screen-space primitives. Rendering and precise hit-testing both
//! read these, so what is drawn is exactly what can be clicked.

use crate::model::{Anchor, Drawing, Kind, rgba};

/// How drawings meet the chart on screen. Points are CSS pixels inside the plot.
pub trait View {
    fn to_screen(&self, a: Anchor) -> [f64; 2];
    fn screen_anchor(&self, p: [f64; 2]) -> Anchor;
    /// Fractional bar index of a time (for bar counts).
    fn index_of(&self, time: f64) -> f64;
    /// Plot size, CSS px.
    fn size(&self) -> [f64; 2];
    /// Chart space for the hit index: (bar index, price in scale units). Stable
    /// while the view pans and zooms.
    fn chart_of(&self, a: Anchor) -> [f64; 2];
    /// Screen point to chart space.
    fn chart_at(&self, p: [f64; 2]) -> [f64; 2];
    fn price_text(&self, price: f64) -> String;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub enum Prim {
    Line {
        a: [f64; 2],
        b: [f64; 2],
        dashed: bool,
    },
    /// Convex polygon; `alpha` multiplies the drawing colour.
    Fill { pts: Vec<[f64; 2]>, alpha: f32 },
    /// Text centred vertically on `p`. `boxed` draws it on a box of the drawing colour.
    Label {
        p: [f64; 2],
        text: String,
        align: Align,
        boxed: bool,
    },
}

pub const FIB_RETRACEMENT: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];
pub const FIB_EXTENSION: [f64; 6] = [0.0, 0.618, 1.0, 1.272, 1.618, 2.618];

/// Rough label box (no font metrics on this side): about 7 px a character.
pub fn label_box(p: [f64; 2], text: &str, align: Align) -> [f64; 4] {
    let w = 7.0 * text.chars().count() as f64 + 10.0;
    let x0 = match align {
        Align::Left => p[0] - 4.0,
        Align::Center => p[0] - w / 2.0,
        Align::Right => p[0] - w + 4.0,
    };
    [x0, p[1] - 10.0, x0 + w, p[1] + 10.0]
}

/// Stretch the segment a→b to the plot edges, backwards and/or forwards.
fn extend(a: [f64; 2], b: [f64; 2], back: bool, fwd: bool, size: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let d = [b[0] - a[0], b[1] - a[1]];
    if d[0].abs() < 1e-9 && d[1].abs() < 1e-9 {
        return (a, b);
    }
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    for k in 0..2 {
        let (min, max) = (-20.0, size[k] + 20.0);
        if d[k].abs() < 1e-12 {
            continue;
        }
        let (t0, t1) = ((min - a[k]) / d[k], (max - a[k]) / d[k]);
        lo = lo.max(t0.min(t1));
        hi = hi.min(t0.max(t1));
    }
    let at = |t: f64| [a[0] + d[0] * t, a[1] + d[1] * t];
    let a2 = if back && lo.is_finite() {
        at(lo.min(0.0))
    } else {
        a
    };
    let b2 = if fwd && hi.is_finite() {
        at(hi.max(1.0))
    } else {
        b
    };
    (a2, b2)
}

fn duration(secs: f64) -> String {
    let s = secs.abs().round() as i64;
    let (d, h, m) = (s / 86_400, (s % 86_400) / 3600, (s % 3600) / 60);
    match (d, h, m) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

fn rect(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    vec![a, [b[0], a[1]], b, [a[0], b[1]]]
}

fn outline(out: &mut Vec<Prim>, pts: &[[f64; 2]], dashed: bool) {
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        out.push(Prim::Line { a, b, dashed });
    }
}

/// Arrowhead at `tip` pointing along from→tip, as a filled triangle.
fn arrowhead(out: &mut Vec<Prim>, from: [f64; 2], tip: [f64; 2], size: f64) {
    let d = [tip[0] - from[0], tip[1] - from[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if len < 1e-6 {
        return;
    }
    let (ux, uy) = (d[0] / len, d[1] / len);
    let base = [tip[0] - ux * size, tip[1] - uy * size];
    let (nx, ny) = (-uy * size * 0.5, ux * size * 0.5);
    out.push(Prim::Fill {
        pts: vec![
            tip,
            [base[0] + nx, base[1] + ny],
            [base[0] - nx, base[1] - ny],
        ],
        alpha: 1.0,
    });
}

/// The primitives of one drawing.
pub fn prims(d: &Drawing, v: &dyn View, out: &mut Vec<Prim>) {
    let p: Vec<[f64; 2]> = d.points.iter().map(|&a| v.to_screen(a)).collect();
    let size = v.size();
    let dashed = d.dashed;
    let line = |out: &mut Vec<Prim>, a, b| out.push(Prim::Line { a, b, dashed });
    match d.kind {
        Kind::Trendline => line(out, p[0], p[1]),
        Kind::Ray => {
            let (a, b) = extend(p[0], p[1], false, true, size);
            line(out, a, b);
        }
        Kind::ExtendedLine => {
            let (a, b) = extend(p[0], p[1], true, true, size);
            line(out, a, b);
        }
        Kind::HorizontalLine => {
            let y = p[0][1];
            line(out, [0.0, y], [size[0], y]);
            out.push(Prim::Label {
                p: [size[0] - 4.0, y],
                text: v.price_text(d.points[0].price),
                align: Align::Right,
                boxed: true,
            });
        }
        Kind::VerticalLine => {
            let x = p[0][0];
            line(out, [x, 0.0], [x, size[1]]);
        }
        Kind::Rectangle => {
            let r = rect(p[0], p[1]);
            out.push(Prim::Fill {
                pts: r.clone(),
                alpha: 0.15,
            });
            outline(out, &r, dashed);
        }
        Kind::ParallelChannel => {
            // The third point sets the parallel line's vertical offset.
            let (a, b, c) = (p[0], p[1], p[2]);
            let dx = b[0] - a[0];
            let on = if dx.abs() < 1e-9 {
                a[1]
            } else {
                a[1] + (b[1] - a[1]) * (c[0] - a[0]) / dx
            };
            let off = c[1] - on;
            let (a2, b2) = ([a[0], a[1] + off], [b[0], b[1] + off]);
            out.push(Prim::Fill {
                pts: vec![a, b, b2, a2],
                alpha: 0.12,
            });
            line(out, a, b);
            line(out, a2, b2);
            out.push(Prim::Line {
                a: [a[0], a[1] + off / 2.0],
                b: [b[0], b[1] + off / 2.0],
                dashed: true,
            });
        }
        Kind::FibRetracement | Kind::FibExtension => {
            let (levels, base, span, x0, x1): (&[f64], f64, f64, f64, f64) =
                if d.kind == Kind::FibRetracement {
                    let (a, b) = (d.points[0].price, d.points[1].price);
                    (
                        &FIB_RETRACEMENT,
                        b,
                        a - b,
                        p[0][0].min(p[1][0]),
                        p[0][0].max(p[1][0]),
                    )
                } else {
                    let (a, b, c) = (d.points[0].price, d.points[1].price, d.points[2].price);
                    let w = (p[1][0] - p[0][0]).abs().max(40.0);
                    (&FIB_EXTENSION, c, b - a, p[2][0], p[2][0] + w)
                };
            let t = d.points[0].time;
            let ys: Vec<f64> = levels
                .iter()
                .map(|l| {
                    v.to_screen(Anchor {
                        time: t,
                        price: base + span * l,
                    })[1]
                })
                .collect();
            if d.kind == Kind::FibRetracement {
                for w in ys.windows(2) {
                    out.push(Prim::Fill {
                        pts: rect([x0, w[0]], [x1, w[1]]),
                        alpha: 0.06,
                    });
                }
            }
            for (l, &y) in levels.iter().zip(&ys) {
                line(out, [x0, y], [x1, y]);
                out.push(Prim::Label {
                    p: [x0 - 4.0, y],
                    text: format!("{l} ({})", v.price_text(base + span * l)),
                    align: Align::Right,
                    boxed: false,
                });
            }
            let guide = if d.kind == Kind::FibRetracement {
                &p[..2]
            } else {
                &p[..3]
            };
            for w in guide.windows(2) {
                out.push(Prim::Line {
                    a: w[0],
                    b: w[1],
                    dashed: true,
                });
            }
        }
        // Text starts just right of its anchor, clear of the handle.
        Kind::Text => out.push(Prim::Label {
            p: [p[0][0] + 7.0, p[0][1]],
            text: if d.text.is_empty() {
                "Text".into()
            } else {
                d.text.clone()
            },
            align: Align::Left,
            boxed: false,
        }),
        Kind::Callout => {
            line(out, p[0], p[1]);
            out.push(Prim::Label {
                p: p[1],
                text: if d.text.is_empty() {
                    "Note".into()
                } else {
                    d.text.clone()
                },
                align: Align::Center,
                boxed: true,
            });
        }
        Kind::ArrowUp | Kind::ArrowDown => {
            let s = if d.kind == Kind::ArrowUp { 1.0 } else { -1.0 };
            let tip = [p[0][0], p[0][1] + 6.0 * s];
            let tail = [tip[0], tip[1] + 26.0 * s];
            out.push(Prim::Fill {
                pts: vec![
                    [tip[0] - 4.0, tip[1] + 10.0 * s],
                    [tip[0] + 4.0, tip[1] + 10.0 * s],
                    [tail[0] + 4.0, tail[1]],
                    [tail[0] - 4.0, tail[1]],
                ],
                alpha: 1.0,
            });
            arrowhead(out, [tip[0], tip[1] + s], tip, 12.0);
            if !d.text.is_empty() {
                out.push(Prim::Label {
                    p: [tail[0], tail[1] + 10.0 * s],
                    text: d.text.clone(),
                    align: Align::Center,
                    boxed: false,
                });
            }
        }
        Kind::Path => {
            for w in p.windows(2) {
                line(out, w[0], w[1]);
            }
            if p.len() >= 2 {
                arrowhead(out, p[p.len() - 2], p[p.len() - 1], 11.0);
            }
        }
        Kind::PriceRange | Kind::DateRange => {
            let (a, b) = (p[0], p[1]);
            out.push(Prim::Fill {
                pts: rect(a, b),
                alpha: 0.15,
            });
            let (pa, pb) = (d.points[0], d.points[1]);
            let text = if d.kind == Kind::PriceRange {
                let diff = pb.price - pa.price;
                let pct = if pa.price != 0.0 {
                    diff / pa.price * 100.0
                } else {
                    0.0
                };
                let sign = if diff >= 0.0 { "+" } else { "−" };
                format!(
                    "{sign}{} ({sign}{:.2}%)",
                    v.price_text(diff.abs()),
                    pct.abs()
                )
            } else {
                let bars = (v.index_of(pb.time) - v.index_of(pa.time)).round();
                format!("{bars} bars, {}", duration(pb.time - pa.time))
            };
            let (from, to) = if d.kind == Kind::PriceRange {
                let x = (a[0] + b[0]) / 2.0;
                ([x, a[1]], [x, b[1]])
            } else {
                let y = (a[1] + b[1]) / 2.0;
                ([a[0], y], [b[0], y])
            };
            out.push(Prim::Line {
                a: from,
                b: to,
                dashed: false,
            });
            arrowhead(out, from, to, 9.0);
            let below = [(a[0] + b[0]) / 2.0, a[1].max(b[1]) + 14.0];
            out.push(Prim::Label {
                p: below,
                text,
                align: Align::Center,
                boxed: true,
            });
        }
    }
}

/// Distance from `p` to the segment a–b.
pub fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (x, y) = (a[0] + d[0] * t - p[0], a[1] + d[1] * t - p[1]);
    (x * x + y * y).sqrt()
}

/// Inside a convex polygon (either winding).
pub fn inside(p: [f64; 2], pts: &[[f64; 2]]) -> bool {
    let mut sign = 0.0;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let c = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if c.abs() < 1e-12 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if c.signum() != sign {
            return false;
        }
    }
    sign != 0.0
}

/// Does the drawing, drawn as `prims`, lie under `p` (within `tol` px of a line)?
pub fn touches(kind: Kind, prims: &[Prim], p: [f64; 2], tol: f64) -> bool {
    let interior = matches!(
        kind,
        Kind::Rectangle
            | Kind::ParallelChannel
            | Kind::PriceRange
            | Kind::DateRange
            | Kind::ArrowUp
            | Kind::ArrowDown
            | Kind::Path
    );
    prims.iter().any(|pr| match pr {
        Prim::Line { a, b, .. } => seg_dist(p, *a, *b) <= tol,
        Prim::Fill { pts, .. } => interior && inside(p, pts),
        Prim::Label {
            p: q, text, align, ..
        } => {
            let [x0, y0, x1, y1] = label_box(*q, text, *align);
            p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1
        }
    })
}

/// Line, fill and text output of a frame, in CSS px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub a: [f32; 2],
    pub b: [f32; 2],
    /// Full width, px. Ends are round, so a zero-length segment is a dot.
    pub width: f32,
    /// Dash length, px (0 = solid).
    pub dash: f32,
    pub color: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub align: Align,
    /// `#rrggbb`.
    pub color: String,
    pub background: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub segs: Vec<Seg>,
    /// Triangles, three vertices each, with colours.
    pub tris: Vec<([f32; 2], [f32; 4])>,
    pub texts: Vec<Text>,
}

impl Scene {
    pub fn clear(&mut self) {
        self.segs.clear();
        self.tris.clear();
        self.texts.clear();
    }

    /// Add one drawing. `emph` widens it (hovered or selected).
    pub fn add(&mut self, d: &Drawing, prims: &[Prim], emph: bool, text_on_box: &str) {
        let color = rgba(&d.color, 1.0);
        let width = d.width + if emph { 1.0 } else { 0.0 };
        let f = |p: [f64; 2]| [p[0] as f32, p[1] as f32];
        for pr in prims {
            match pr {
                Prim::Line { a, b, dashed } => self.segs.push(Seg {
                    a: f(*a),
                    b: f(*b),
                    width,
                    dash: if *dashed { 4.0 + 2.0 * width } else { 0.0 },
                    color,
                }),
                Prim::Fill { pts, alpha } => {
                    let c = [
                        color[0],
                        color[1],
                        color[2],
                        alpha * if emph { 1.3 } else { 1.0 },
                    ];
                    for i in 1..pts.len().saturating_sub(1) {
                        for q in [pts[0], pts[i], pts[i + 1]] {
                            self.tris.push((f(q), c));
                        }
                    }
                }
                Prim::Label {
                    p,
                    text,
                    align,
                    boxed,
                } => self.texts.push(Text {
                    x: p[0] as f32,
                    y: p[1] as f32,
                    text: text.clone(),
                    align: *align,
                    color: if *boxed {
                        text_on_box.into()
                    } else {
                        d.color.clone()
                    },
                    background: boxed.then(|| d.color.clone()),
                }),
            }
        }
    }

    /// Edit handles at the anchors of a selected drawing.
    pub fn handles(&mut self, d: &Drawing, v: &dyn View, background: [f32; 4]) {
        let color = rgba(&d.color, 1.0);
        for &a in &d.points {
            let p = v.to_screen(a);
            let p = [p[0] as f32, p[1] as f32];
            for (width, color) in [(10.0, color), (6.0, background)] {
                self.segs.push(Seg {
                    a: p,
                    b: p,
                    width,
                    dash: 0.0,
                    color,
                });
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 10 px per bar index, 1 px per price unit, time = index * 60, y down.
    pub struct Flat;

    impl View for Flat {
        fn to_screen(&self, a: Anchor) -> [f64; 2] {
            [a.time / 6.0, 500.0 - a.price]
        }
        fn screen_anchor(&self, p: [f64; 2]) -> Anchor {
            Anchor {
                time: p[0] * 6.0,
                price: 500.0 - p[1],
            }
        }
        fn index_of(&self, time: f64) -> f64 {
            time / 60.0
        }
        fn size(&self) -> [f64; 2] {
            [800.0, 500.0]
        }
        fn chart_of(&self, a: Anchor) -> [f64; 2] {
            [a.time / 60.0, a.price]
        }
        fn chart_at(&self, p: [f64; 2]) -> [f64; 2] {
            [p[0] / 10.0, 500.0 - p[1]]
        }
        fn price_text(&self, price: f64) -> String {
            format!("{price:.2}")
        }
    }

    pub fn drawing(id: u32, kind: Kind, pts: &[(f64, f64)]) -> Drawing {
        Drawing {
            id,
            kind,
            points: pts
                .iter()
                .map(|&(x, y)| Flat.screen_anchor([x, y]))
                .collect(),
            color: "#2962ff".into(),
            width: 1.5,
            dashed: false,
            text: String::new(),
            layer: 0,
        }
    }

    #[test]
    fn every_tool_builds_and_can_be_hit() {
        for kind in Kind::ALL {
            let n = kind.anchors().unwrap_or(3);
            let pts = [(100.0, 100.0), (300.0, 200.0), (400.0, 150.0)];
            let d = drawing(1, kind, &pts[..n]);
            let mut out = Vec::new();
            prims(&d, &Flat, &mut out);
            assert!(!out.is_empty(), "{kind:?}");
            // Somewhere on it is hittable: try its own first point and its lines.
            let hit = out.iter().any(|pr| match pr {
                Prim::Line { a, b, .. } => {
                    touches(kind, &out, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], 4.0)
                }
                Prim::Label { p, .. } => touches(kind, &out, *p, 4.0),
                Prim::Fill { pts, .. } => touches(kind, &out, pts[0], 4.0),
            });
            assert!(hit, "{kind:?}");
            // Far away is not.
            assert!(
                !touches(kind, &out, [790.0, 495.0], 4.0)
                    || matches!(kind, Kind::ExtendedLine | Kind::HorizontalLine | Kind::Ray),
                "{kind:?}"
            );
            let mut scene = Scene::default();
            scene.add(&d, &out, false, "#ffffff");
            scene.handles(&d, &Flat, [0.0; 4]);
            assert_eq!(scene.tris.len() % 3, 0);
        }
    }

    #[test]
    fn lines_extend_to_the_edges() {
        let d = drawing(1, Kind::ExtendedLine, &[(100.0, 100.0), (200.0, 100.0)]);
        let mut out = Vec::new();
        prims(&d, &Flat, &mut out);
        let Prim::Line { a, b, .. } = out[0] else {
            panic!()
        };
        assert!(a[0] <= 0.0 && b[0] >= 800.0);
        let r = drawing(1, Kind::Ray, &[(100.0, 100.0), (200.0, 200.0)]);
        out.clear();
        prims(&r, &Flat, &mut out);
        let Prim::Line { a, b, .. } = out[0] else {
            panic!()
        };
        assert_eq!(a, [100.0, 100.0]);
        assert!(b[1] >= 500.0);
    }

    #[test]
    fn fib_levels_and_range_labels() {
        let d = drawing(1, Kind::FibRetracement, &[(100.0, 400.0), (300.0, 100.0)]);
        let mut out = Vec::new();
        prims(&d, &Flat, &mut out);
        let labels: Vec<&String> = out
            .iter()
            .filter_map(|p| match p {
                Prim::Label { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        // Point 1 at price 100, point 2 at 400: level 0 is point 2, 1 is point 1.
        assert_eq!(labels[0], "0 (400.00)");
        assert_eq!(labels[4], "0.618 (214.60)");
        assert_eq!(labels[6], "1 (100.00)");
        let r = drawing(1, Kind::PriceRange, &[(100.0, 400.0), (200.0, 300.0)]);
        out.clear();
        prims(&r, &Flat, &mut out);
        assert!(
            out.iter()
                .any(|p| matches!(p, Prim::Label { text, .. } if text == "+100.00 (+100.00%)"))
        );
        let t = drawing(1, Kind::DateRange, &[(100.0, 400.0), (400.0, 300.0)]);
        out.clear();
        prims(&t, &Flat, &mut out);
        assert!(
            out.iter()
                .any(|p| matches!(p, Prim::Label { text, .. } if text == "30 bars, 30m"))
        );
    }
}
