//! Each drawing as screen-space primitives. Rendering and precise hit-testing both
//! read these, so what is drawn is exactly what can be clicked.

use crate::model::{Anchor, Cap, Drawing, Kind, LineStyle, TextAlign, rgba};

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
    /// The bars (as stored, not Heikin-Ashi) whose open times lie in [t0, t1].
    fn bars_in(&self, _t0: f64, _t1: f64) -> Option<BarSlice<'_>> {
        None
    }
    /// Volume traded between two times (inclusive bars), if the view has bars.
    fn volume_between(&self, t0: f64, t1: f64) -> Option<f64> {
        let b = self.bars_in(t0, t1)?;
        (!b.time.is_empty()).then(|| b.volume.iter().sum())
    }
}

/// Bars a drawing reads (regression, VWAP, volume profiles).
#[derive(Clone, Copy, Debug)]
pub struct BarSlice<'a> {
    pub time: &'a [i64],
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
}

impl BarSlice<'_> {
    pub fn len(&self) -> usize {
        self.time.len()
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A text colour: the drawing's, the one that reads on a box of the drawing's
/// colour, or a given `#rrggbb`.
#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Drawing,
    OnBox,
    Css(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Font {
    /// px; 0 is the chart's 12 px.
    pub size: u8,
    pub bold: bool,
    pub italic: bool,
}

impl Font {
    pub const PLAIN: Font = Font {
        size: 0,
        bold: false,
        italic: false,
    };
    pub const BOLD: Font = Font {
        size: 0,
        bold: true,
        italic: false,
    };

    pub fn px(self) -> f64 {
        if self.size == 0 {
            12.0
        } else {
            self.size as f64
        }
    }
}

#[derive(Clone, Debug)]
pub enum Prim {
    Line {
        a: [f64; 2],
        b: [f64; 2],
        style: LineStyle,
    },
    /// Convex polygon; `alpha` multiplies the colour (the drawing's, or `rgb`).
    Fill {
        pts: Vec<[f64; 2]>,
        alpha: f32,
        rgb: Option<[f32; 3]>,
    },
    /// A polyline of its own width (None: the drawing's) and opacity.
    Stroke {
        pts: Vec<[f64; 2]>,
        width: Option<f32>,
        alpha: f32,
        rgb: Option<[f32; 3]>,
    },
    /// Text centred vertically on `p`, on a box of `bg` when given.
    Label {
        p: [f64; 2],
        text: String,
        align: Align,
        ink: Ink,
        bg: Option<Ink>,
        font: Font,
    },
}

pub const FIB_RETRACEMENT: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];
pub const FIB_EXTENSION: [f64; 6] = [0.0, 0.618, 1.0, 1.272, 1.618, 2.618];

pub(crate) const GREEN: &str = "#22b07d";
pub(crate) const RED: &str = "#ec5a72";

/// Rough label box (no font metrics on this side): about 7 px a character at 12 px.
pub fn label_box(p: [f64; 2], text: &str, align: Align) -> [f64; 4] {
    label_box_font(p, text, align, Font::PLAIN)
}

pub fn label_box_font(p: [f64; 2], text: &str, align: Align, font: Font) -> [f64; 4] {
    let k = font.px() / 12.0;
    let w = 7.0 * k * text.chars().count() as f64 + 10.0;
    let h = 10.0 * k;
    let x0 = match align {
        Align::Left => p[0] - 4.0,
        Align::Center => p[0] - w / 2.0,
        Align::Right => p[0] - w + 4.0,
    };
    [x0, p[1] - h, x0 + w, p[1] + h]
}

/// Stretch the segment a→b to the plot edges, backwards and/or forwards.
pub(crate) fn extend(
    a: [f64; 2],
    b: [f64; 2],
    back: bool,
    fwd: bool,
    size: [f64; 2],
) -> ([f64; 2], [f64; 2]) {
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

pub fn duration(secs: f64) -> String {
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

/// 1234567 → "1.23M".
pub(crate) fn compact(v: f64) -> String {
    let a = v.abs();
    if a >= 1e9 {
        format!("{:.2}B", v / 1e9)
    } else if a >= 1e6 {
        format!("{:.2}M", v / 1e6)
    } else if a >= 1e4 {
        format!("{:.1}K", v / 1e3)
    } else {
        format!("{v:.0}")
    }
}

pub(crate) fn rect(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    vec![a, [b[0], a[1]], b, [a[0], b[1]]]
}

pub fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

pub(crate) fn outline(out: &mut Vec<Prim>, pts: &[[f64; 2]], style: LineStyle) {
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        out.push(Prim::Line { a, b, style });
    }
}

/// Arrowhead at `tip` pointing along from→tip, as a filled triangle.
pub(crate) fn arrowhead(out: &mut Vec<Prim>, from: [f64; 2], tip: [f64; 2], size: f64) {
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
        rgb: None,
    });
}

/// What ends a line at `tip` (coming from `from`).
fn cap(out: &mut Vec<Prim>, c: Cap, from: [f64; 2], tip: [f64; 2], width: f32) {
    match c {
        Cap::None => {}
        Cap::Arrow => arrowhead(out, from, tip, 9.0 + 2.0 * width as f64),
        Cap::Dot => out.push(Prim::Stroke {
            pts: vec![tip, tip],
            width: Some(3.0 * width + 4.0),
            alpha: 1.0,
            rgb: None,
        }),
    }
}

/// Points around an ellipse (centre, radii), screen space.
pub(crate) fn ellipse(c: [f64; 2], r: [f64; 2], n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let t = i as f64 / n as f64 * std::f64::consts::TAU;
            [c[0] + r[0] * t.cos(), c[1] + r[1] * t.sin()]
        })
        .collect()
}

/// Corner-cutting smoothing for freehand strokes.
fn chaikin(pts: &[[f64; 2]], rounds: usize) -> Vec<[f64; 2]> {
    let mut cur = pts.to_vec();
    for _ in 0..rounds {
        if cur.len() < 3 {
            break;
        }
        let mut next = Vec::with_capacity(cur.len() * 2);
        next.push(cur[0]);
        for w in cur.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push([0.75 * a[0] + 0.25 * b[0], 0.75 * a[1] + 0.25 * b[1]]);
            next.push([0.25 * a[0] + 0.75 * b[0], 0.25 * a[1] + 0.75 * b[1]]);
        }
        next.push(cur[cur.len() - 1]);
        cur = next;
    }
    cur
}

/// Triangles of a simple polygon (ear clipping), as convex fills.
pub(crate) fn triangulate(pts: &[[f64; 2]]) -> Vec<[[f64; 2]; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let ccw = area > 0.0;
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::new();
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut cut = None;
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            let cr = cross(a, b, c);
            if (cr > 0.0) != ccw || cr.abs() < 1e-9 {
                continue;
            }
            let tri = [a, b, c];
            let empty = idx
                .iter()
                .filter(|&&j| j != ia && j != ib && j != ic)
                .all(|&j| !inside(pts[j], &tri));
            if empty {
                out.push(tri);
                cut = Some(k);
                break;
            }
        }
        match cut {
            Some(k) => {
                idx.remove(k);
            }
            None => break,
        }
    }
    if idx.len() == 3 {
        out.push([pts[idx[0]], pts[idx[1]], pts[idx[2]]]);
    }
    out
}

fn style_of(d: &Drawing) -> LineStyle {
    if d.dashed && d.params.line == LineStyle::Solid {
        LineStyle::Dashed
    } else {
        d.params.line
    }
}

fn font_of(d: &Drawing) -> Font {
    Font {
        size: d.params.text_size,
        bold: d.params.bold,
        italic: d.params.italic,
    }
}

pub(crate) fn rgb_of(css: &str) -> [f32; 3] {
    let c = rgba(css, 1.0);
    [c[0], c[1], c[2]]
}

/// Lines of text (empty: `default`).
fn lines_of<'a>(d: &'a Drawing, default: &'a str) -> Vec<&'a str> {
    let t = if d.text.trim().is_empty() {
        default
    } else {
        d.text.as_str()
    };
    t.lines().collect()
}

pub(crate) struct Ctx<'a> {
    pub d: &'a Drawing,
    pub v: &'a dyn View,
    pub style: LineStyle,
    pub font: Font,
}

impl Ctx<'_> {
    pub(crate) fn line(&self, out: &mut Vec<Prim>, a: [f64; 2], b: [f64; 2]) {
        out.push(Prim::Line {
            a,
            b,
            style: self.style,
        });
    }

    pub(crate) fn fill(&self, out: &mut Vec<Prim>, pts: Vec<[f64; 2]>, default_alpha: f32) {
        out.push(Prim::Fill {
            pts,
            alpha: self.d.params.fill_opacity.unwrap_or(default_alpha),
            rgb: self.d.params.fill.as_deref().map(rgb_of),
        });
    }

    /// The drawing's text as a label (nothing when it has none).
    pub(crate) fn text(&self, out: &mut Vec<Prim>, p: [f64; 2], align: Align) {
        if self.d.text.trim().is_empty() {
            return;
        }
        self.label(out, p, self.d.text.clone(), align, None);
    }

    pub(crate) fn label(
        &self,
        out: &mut Vec<Prim>,
        p: [f64; 2],
        text: String,
        align: Align,
        bg: Option<Ink>,
    ) {
        let bg = bg.or_else(|| self.d.params.text_background.clone().map(Ink::Css));
        out.push(Prim::Label {
            p,
            ink: if bg == Some(Ink::Drawing) {
                Ink::OnBox
            } else {
                Ink::Drawing
            },
            text,
            align,
            bg,
            font: self.font,
        });
    }

    /// Boxed label on a fixed colour, white text.
    pub(crate) fn tag(
        &self,
        out: &mut Vec<Prim>,
        p: [f64; 2],
        text: String,
        align: Align,
        css: &str,
    ) {
        out.push(Prim::Label {
            p,
            text,
            align,
            ink: Ink::Css("#ffffff".into()),
            bg: Some(Ink::Css(css.into())),
            font: Font::PLAIN,
        });
    }

    pub(crate) fn price(&self, p: f64) -> String {
        self.v.price_text(p)
    }

    /// "+12.30 (+1.20%)".
    pub(crate) fn change(&self, from: f64, to: f64) -> String {
        let diff = to - from;
        let pct = if from != 0.0 {
            diff / from * 100.0
        } else {
            0.0
        };
        let sign = if diff >= 0.0 { "+" } else { "−" };
        format!("{sign}{} ({sign}{:.2}%)", self.price(diff.abs()), pct.abs())
    }

    /// "15 bars, 15d".
    pub(crate) fn span(&self, t0: f64, t1: f64) -> String {
        let bars = (self.v.index_of(t1) - self.v.index_of(t0)).round();
        format!("{bars} bars, {}", duration(t1 - t0))
    }

    /// A multi-line text box with its top-left corner at `p`.
    pub(crate) fn text_box(
        &self,
        out: &mut Vec<Prim>,
        p: [f64; 2],
        lines: &[&str],
        fill: Option<f32>,
    ) -> [f64; 4] {
        let k = self.font.px() / 12.0;
        let lh = 18.0 * k;
        let chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let w = 7.0 * k * chars as f64 + 14.0;
        let h = lh * lines.len() as f64 + 6.0;
        let r = [p[0], p[1], p[0] + w, p[1] + h];
        if let Some(a) = fill {
            let pts = rect([r[0], r[1]], [r[2], r[3]]);
            out.push(Prim::Fill {
                pts,
                alpha: a,
                rgb: self.d.params.text_background.as_deref().map(rgb_of),
            });
        }
        let ink = if fill.is_some() && self.d.params.text_background.is_none() {
            Ink::OnBox
        } else {
            Ink::Drawing
        };
        for (i, l) in lines.iter().enumerate() {
            out.push(Prim::Label {
                p: [p[0] + 7.0, p[1] + 3.0 + lh * (i as f64 + 0.5)],
                text: (*l).to_string(),
                align: Align::Left,
                ink: ink.clone(),
                bg: None,
                font: self.font,
            });
        }
        r
    }
}

/// Position tools: the derived stop (1:1 with the target) while placing, and the
/// target and stop kept on one time.
pub fn derive(d: &mut Drawing, creating: bool, moved: Option<usize>) {
    if !matches!(d.kind, Kind::LongPosition | Kind::ShortPosition) || d.points.len() != 3 {
        return;
    }
    if creating {
        let (e, t) = (d.points[0].price, d.points[1].price);
        d.points[2] = Anchor {
            time: d.points[1].time,
            price: e - (t - e),
        };
        return;
    }
    match moved {
        Some(2) => d.points[1].time = d.points[2].time,
        _ => d.points[2].time = d.points[1].time,
    }
}

/// The primitives of one drawing.
pub fn prims(d: &Drawing, v: &dyn View, out: &mut Vec<Prim>) {
    let p: Vec<[f64; 2]> = d.points.iter().map(|&a| v.to_screen(a)).collect();
    if p.is_empty() {
        return;
    }
    let size = v.size();
    let c = Ctx {
        d,
        v,
        style: style_of(d),
        font: font_of(d),
    };
    let pr = &d.params;
    if crate::channels::prims(&c, &p, out)
        || crate::fibgann::prims(&c, &p, out)
        || crate::patterns::prims(&c, &p, out)
        || crate::extras::prims(&c, &p, out)
    {
        return;
    }
    match d.kind {
        Kind::Trendline | Kind::InfoLine | Kind::Arrow => {
            let (a, b) = extend(p[0], p[1], pr.extend_left, pr.extend_right, size);
            c.line(out, a, b);
            if !pr.extend_left {
                cap(out, pr.start_cap, p[1], p[0], d.width);
            }
            let end = if d.kind == Kind::Arrow && pr.end_cap == Cap::None {
                Cap::Arrow
            } else {
                pr.end_cap
            };
            if !pr.extend_right {
                cap(out, end, p[0], p[1], d.width);
            }
            let mid = [(p[0][0] + p[1][0]) / 2.0, (p[0][1] + p[1][1]) / 2.0];
            if d.kind == Kind::InfoLine {
                let (pa, pb) = (d.points[0], d.points[1]);
                let deg = (-(p[1][1] - p[0][1])).atan2(p[1][0] - p[0][0]).to_degrees();
                let text = format!(
                    "{} · {} · {deg:.1}°",
                    c.change(pa.price, pb.price),
                    c.span(pa.time, pb.time)
                );
                let below = [mid[0], p[0][1].max(p[1][1]) + 16.0];
                c.label(out, below, text, Align::Center, Some(Ink::Drawing));
            } else {
                c.text(out, [mid[0], mid[1] - 12.0], Align::Center);
            }
        }
        Kind::Ray => {
            let (a, b) = extend(p[0], p[1], false, true, size);
            c.line(out, a, b);
        }
        Kind::ExtendedLine => {
            let (a, b) = extend(p[0], p[1], true, true, size);
            c.line(out, a, b);
        }
        Kind::TrendAngle => {
            let (a, b) = (p[0], p[1]);
            c.line(out, a, b);
            let len = dist(a, b).max(40.0);
            let right = if b[0] >= a[0] { 1.0 } else { -1.0 };
            out.push(Prim::Line {
                a,
                b: [a[0] + right * len.min(80.0), a[1]],
                style: LineStyle::Dashed,
            });
            let ang = (-(b[1] - a[1])).atan2((b[0] - a[0]) * right);
            let r = 28.0f64.min(len * 0.6);
            let arc: Vec<[f64; 2]> = (0..=16)
                .map(|i| {
                    let t = ang * i as f64 / 16.0;
                    [a[0] + right * r * t.cos(), a[1] - r * t.sin()]
                })
                .collect();
            for w in arc.windows(2) {
                c.line(out, w[0], w[1]);
            }
            let deg = (-(b[1] - a[1])).atan2(b[0] - a[0]).to_degrees();
            c.label(
                out,
                [a[0] + right * (r + 8.0), a[1] - (ang / 2.0).sin() * r - 2.0],
                format!("{deg:.1}°"),
                if right > 0.0 {
                    Align::Left
                } else {
                    Align::Right
                },
                None,
            );
        }
        Kind::HorizontalLine | Kind::HorizontalRay | Kind::CrossLine => {
            let y = p[0][1];
            let x0 = if d.kind == Kind::HorizontalRay {
                p[0][0]
            } else {
                0.0
            };
            c.line(out, [x0, y], [size[0], y]);
            if d.kind == Kind::CrossLine {
                c.line(out, [p[0][0], 0.0], [p[0][0], size[1]]);
            }
            c.label(
                out,
                [size[0] - 4.0, y],
                c.price(d.points[0].price),
                Align::Right,
                Some(Ink::Drawing),
            );
            c.text(out, [x0.max(0.0) + 8.0, y - 12.0], Align::Left);
        }
        Kind::VerticalLine => {
            let x = p[0][0];
            c.line(out, [x, 0.0], [x, size[1]]);
            c.text(out, [x + 6.0, 14.0], Align::Left);
        }
        Kind::Rectangle => {
            let x1 = if pr.extend_right {
                size[0] + 20.0
            } else {
                p[1][0]
            };
            let x0 = if pr.extend_left { -20.0 } else { p[0][0] };
            let r = rect([x0, p[0][1]], [x1, p[1][1]]);
            c.fill(out, r.clone(), 0.15);
            outline(out, &r, c.style);
            let top = p[0][1].min(p[1][1]);
            c.text(out, [(p[0][0] + p[1][0]) / 2.0, top + 12.0], Align::Center);
        }
        Kind::ParallelChannel => {
            // The third point sets the parallel line's vertical offset.
            let (a, b, q) = (p[0], p[1], p[2]);
            let dx = b[0] - a[0];
            let on = if dx.abs() < 1e-9 {
                a[1]
            } else {
                a[1] + (b[1] - a[1]) * (q[0] - a[0]) / dx
            };
            let off = q[1] - on;
            let (a, b) = extend(a, b, pr.extend_left, pr.extend_right, size);
            let (a2, b2) = ([a[0], a[1] + off], [b[0], b[1] + off]);
            c.fill(out, vec![a, b, b2, a2], 0.12);
            c.line(out, a, b);
            c.line(out, a2, b2);
            out.push(Prim::Line {
                a: [a[0], a[1] + off / 2.0],
                b: [b[0], b[1] + off / 2.0],
                style: LineStyle::Dashed,
            });
        }
        Kind::FibRetracement | Kind::FibExtension => {
            let retr = d.kind == Kind::FibRetracement;
            let defaults: &[f64] = if retr {
                &FIB_RETRACEMENT
            } else {
                &FIB_EXTENSION
            };
            let levels: Vec<(f64, Option<&str>)> = if pr.levels.is_empty() {
                defaults.iter().map(|&l| (l, None)).collect()
            } else {
                pr.levels
                    .iter()
                    .filter(|l| l.enabled)
                    .map(|l| (l.value, l.color.as_deref()))
                    .collect()
            };
            let (base, span, mut x0, mut x1) = if retr {
                let (a, b) = (d.points[0].price, d.points[1].price);
                (b, a - b, p[0][0].min(p[1][0]), p[0][0].max(p[1][0]))
            } else {
                let (a, b, q) = (d.points[0].price, d.points[1].price, d.points[2].price);
                let w = (p[1][0] - p[0][0]).abs().max(40.0);
                (q, b - a, p[2][0], p[2][0] + w)
            };
            if pr.extend_left {
                x0 = -20.0;
            }
            if pr.extend_right {
                x1 = size[0] + 20.0;
            }
            let t = d.points[0].time;
            let ys: Vec<f64> = levels
                .iter()
                .map(|(l, _)| {
                    v.to_screen(Anchor {
                        time: t,
                        price: base + span * l,
                    })[1]
                })
                .collect();
            if retr {
                for (i, w) in ys.windows(2).enumerate() {
                    out.push(Prim::Fill {
                        pts: rect([x0, w[0]], [x1, w[1]]),
                        alpha: pr.fill_opacity.unwrap_or(0.06),
                        rgb: levels[i + 1].1.or(pr.fill.as_deref()).map(rgb_of),
                    });
                }
            }
            for ((l, col), &y) in levels.iter().zip(&ys) {
                match col {
                    Some(col) => out.push(Prim::Stroke {
                        pts: vec![[x0, y], [x1, y]],
                        width: None,
                        alpha: 1.0,
                        rgb: Some(rgb_of(col)),
                    }),
                    None => c.line(out, [x0, y], [x1, y]),
                }
                let ink = col.map_or(Ink::Drawing, |s| Ink::Css(s.to_string()));
                out.push(Prim::Label {
                    p: [
                        if pr.extend_left {
                            x1.min(size[0]) - 4.0
                        } else {
                            x0 - 4.0
                        },
                        y,
                    ],
                    text: format!("{l} ({})", v.price_text(base + span * l)),
                    align: Align::Right,
                    ink,
                    bg: None,
                    font: c.font,
                });
            }
            let guide = if retr { &p[..2] } else { &p[..3] };
            for w in guide.windows(2) {
                out.push(Prim::Line {
                    a: w[0],
                    b: w[1],
                    style: LineStyle::Dashed,
                });
            }
        }
        // Text starts just right of its anchor, clear of the handle.
        Kind::Text => {
            let (q, align) = match pr.text_align {
                TextAlign::Left => ([p[0][0] + 7.0, p[0][1]], Align::Left),
                TextAlign::Center => (p[0], Align::Center),
                TextAlign::Right => ([p[0][0] - 7.0, p[0][1]], Align::Right),
            };
            let text = if d.text.is_empty() {
                "Text".to_string()
            } else {
                d.text.clone()
            };
            c.label(out, q, text, align, None);
        }
        Kind::Callout => {
            c.line(out, p[0], p[1]);
            let text = if d.text.is_empty() {
                "Note".into()
            } else {
                d.text.clone()
            };
            c.label(out, p[1], text, Align::Center, Some(Ink::Drawing));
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
                rgb: None,
            });
            arrowhead(out, [tip[0], tip[1] + s], tip, 12.0);
            c.text(out, [tail[0], tail[1] + 10.0 * s], Align::Center);
        }
        Kind::Path => {
            for w in p.windows(2) {
                c.line(out, w[0], w[1]);
            }
            if p.len() >= 2 {
                arrowhead(out, p[p.len() - 2], p[p.len() - 1], 11.0);
            }
        }
        Kind::Polyline => {
            if pr.closed && p.len() >= 3 {
                for t in triangulate(&p) {
                    c.fill(out, t.to_vec(), 0.15);
                }
                outline(out, &p, c.style);
            } else {
                for w in p.windows(2) {
                    c.line(out, w[0], w[1]);
                }
                if p.len() >= 2 {
                    cap(out, pr.start_cap, p[1], p[0], d.width);
                    cap(out, pr.end_cap, p[p.len() - 2], p[p.len() - 1], d.width);
                }
            }
        }
        Kind::Brush | Kind::Highlighter => {
            let pts = chaikin(&p, 2);
            if d.kind == Kind::Highlighter {
                out.push(Prim::Stroke {
                    pts,
                    width: Some((d.width * 6.0).max(10.0)),
                    alpha: pr.fill_opacity.unwrap_or(0.35),
                    rgb: None,
                });
            } else {
                if pts.len() >= 2 {
                    cap(out, pr.start_cap, pts[1], pts[0], d.width);
                    cap(
                        out,
                        pr.end_cap,
                        pts[pts.len() - 2],
                        pts[pts.len() - 1],
                        d.width,
                    );
                }
                out.push(Prim::Stroke {
                    pts,
                    width: None,
                    alpha: 1.0,
                    rgb: None,
                });
            }
        }
        Kind::ArrowMarker => {
            let (a, b) = (p[0], p[1]);
            let len = dist(a, b);
            if len > 1e-6 {
                let (ux, uy) = ((b[0] - a[0]) / len, (b[1] - a[1]) / len);
                let head = 18.0f64.min(len * 0.6);
                let base = [b[0] - ux * head, b[1] - uy * head];
                let n = |w: f64| [-uy * w, ux * w];
                let (s, h) = (n(4.0), n(11.0));
                c.fill(
                    out,
                    vec![
                        [a[0] + s[0], a[1] + s[1]],
                        [base[0] + s[0], base[1] + s[1]],
                        [base[0] - s[0], base[1] - s[1]],
                        [a[0] - s[0], a[1] - s[1]],
                    ],
                    1.0,
                );
                c.fill(
                    out,
                    vec![
                        b,
                        [base[0] + h[0], base[1] + h[1]],
                        [base[0] - h[0], base[1] - h[1]],
                    ],
                    1.0,
                );
                c.text(out, [a[0] - ux * 14.0, a[1] - uy * 14.0], Align::Center);
            }
        }
        Kind::RotatedRectangle => {
            let (a, b, q) = (p[0], p[1], p[2]);
            let len = dist(a, b);
            let (nx, ny) = if len > 1e-9 {
                (-(b[1] - a[1]) / len, (b[0] - a[0]) / len)
            } else {
                (0.0, 1.0)
            };
            let w = (q[0] - a[0]) * nx + (q[1] - a[1]) * ny;
            let r = vec![
                a,
                b,
                [b[0] + nx * w, b[1] + ny * w],
                [a[0] + nx * w, a[1] + ny * w],
            ];
            c.fill(out, r.clone(), 0.15);
            outline(out, &r, c.style);
        }
        Kind::Circle | Kind::Ellipse => {
            let (ctr, r) = if d.kind == Kind::Circle {
                let r = dist(p[0], p[1]);
                (p[0], [r, r])
            } else {
                (
                    [(p[0][0] + p[1][0]) / 2.0, (p[0][1] + p[1][1]) / 2.0],
                    [
                        (p[1][0] - p[0][0]).abs() / 2.0,
                        (p[1][1] - p[0][1]).abs() / 2.0,
                    ],
                )
            };
            let n = ((r[0].max(r[1]) / 3.0) as usize).clamp(24, 96);
            let pts = ellipse(ctr, r, n);
            c.fill(out, pts.clone(), 0.15);
            outline(out, &pts, c.style);
        }
        Kind::Triangle => {
            c.fill(out, p.clone(), 0.15);
            outline(out, &p, c.style);
        }
        Kind::Arc => {
            // A quadratic curve through the third point at its middle.
            let (a, b, q) = (p[0], p[1], p[2]);
            let ctl = [
                2.0 * q[0] - (a[0] + b[0]) / 2.0,
                2.0 * q[1] - (a[1] + b[1]) / 2.0,
            ];
            let pts: Vec<[f64; 2]> = (0..=32)
                .map(|i| {
                    let t = i as f64 / 32.0;
                    let u = 1.0 - t;
                    [
                        u * u * a[0] + 2.0 * u * t * ctl[0] + t * t * b[0],
                        u * u * a[1] + 2.0 * u * t * ctl[1] + t * t * b[1],
                    ]
                })
                .collect();
            for w in pts.windows(2) {
                c.line(out, w[0], w[1]);
            }
        }
        Kind::LongPosition | Kind::ShortPosition => {
            let dir = if d.kind == Kind::LongPosition {
                1.0
            } else {
                -1.0
            };
            let (e, t, s) = (d.points[0].price, d.points[1].price, d.points[2].price);
            let (x0, x1) = (
                p[0][0].min(p[1][0]),
                p[0][0].max(p[1][0]).max(p[0][0] + 20.0),
            );
            let (ye, yt, ys) = (p[0][1], p[1][1], p[2][1]);
            out.push(Prim::Fill {
                pts: rect([x0, ye], [x1, yt]),
                alpha: 0.22,
                rgb: Some(rgb_of(GREEN)),
            });
            out.push(Prim::Fill {
                pts: rect([x0, ye], [x1, ys]),
                alpha: 0.22,
                rgb: Some(rgb_of(RED)),
            });
            c.line(out, [x0, ye], [x1, ye]);
            let risk = pr.risk();
            let qty = risk.quantity((e - s).abs());
            let (gain, loss) = ((t - e) * dir, (e - s) * dir);
            let rr = if loss.abs() > 0.0 { gain / loss } else { 0.0 };
            let xm = (x0 + x1) / 2.0;
            let money = |x: f64| {
                let sign = if x >= 0.0 { "+" } else { "−" };
                format!("{sign}{}", c.price((x * qty).abs()))
            };
            let side = |y: f64, other: f64| if y <= other { y - 12.0 } else { y + 12.0 };
            c.tag(
                out,
                [xm, side(yt, ye)],
                format!("Target {} {} {}", c.price(t), c.change(e, t), money(gain)),
                Align::Center,
                GREEN,
            );
            c.tag(
                out,
                [xm, side(ys, ye)],
                format!("Stop {} {} {}", c.price(s), c.change(e, s), money(-loss)),
                Align::Center,
                RED,
            );
            let mut mid = format!(
                "{} {} · Qty {} · R:R {rr:.2}",
                if dir > 0.0 { "Long" } else { "Short" },
                c.price(e),
                compact(qty)
            );
            if !d.text.trim().is_empty() {
                mid = format!("{mid} · {}", d.text.trim());
            }
            c.label(out, [xm, ye], mid, Align::Center, Some(Ink::Drawing));
        }
        Kind::ForecastBox => {
            let (a, b) = (p[0], p[1]);
            out.push(Prim::Line {
                a,
                b,
                style: LineStyle::Dashed,
            });
            arrowhead(out, a, b, 10.0);
            out.push(Prim::Stroke {
                pts: vec![a, a],
                width: Some(8.0),
                alpha: 1.0,
                rgb: None,
            });
            let (pa, pb) = (d.points[0], d.points[1]);
            let up = pb.price >= pa.price;
            let text = format!(
                "{} in {}",
                c.change(pa.price, pb.price),
                c.span(pa.time, pb.time)
            );
            let y = if up { b[1] - 16.0 } else { b[1] + 16.0 };
            c.tag(
                out,
                [b[0], y],
                text,
                Align::Center,
                if up { GREEN } else { RED },
            );
        }
        Kind::PriceLabel => {
            let q = [p[0][0] + 10.0, p[0][1] - 16.0];
            c.line(out, p[0], q);
            let text = if d.text.trim().is_empty() {
                c.price(d.points[0].price)
            } else {
                d.text.clone()
            };
            c.label(out, q, text, Align::Left, Some(Ink::Drawing));
        }
        Kind::PriceNote => {
            c.line(out, p[0], p[1]);
            out.push(Prim::Stroke {
                pts: vec![p[0], p[0]],
                width: Some(6.0),
                alpha: 1.0,
                rgb: None,
            });
            let mut text = c.price(d.points[0].price);
            if !d.text.trim().is_empty() {
                text = format!("{text} · {}", d.text.trim());
            }
            c.label(out, p[1], text, Align::Center, Some(Ink::Drawing));
        }
        Kind::Note => {
            let q = p[0];
            out.push(Prim::Fill {
                pts: vec![
                    [q[0] - 7.0, q[1] - 7.0],
                    [q[0] + 7.0, q[1] - 7.0],
                    [q[0] + 7.0, q[1] + 3.0],
                    [q[0] + 3.0, q[1] + 7.0],
                    [q[0] - 7.0, q[1] + 7.0],
                ],
                alpha: 1.0,
                rgb: None,
            });
            if !pr.collapsed {
                c.text_box(
                    out,
                    [q[0] + 12.0, q[1] - 10.0],
                    &lines_of(d, "Note"),
                    Some(0.92),
                );
            }
        }
        Kind::Comment => {
            let q = p[0];
            let lines = lines_of(d, "Comment");
            let k = c.font.px() / 12.0;
            let h = 18.0 * k * lines.len() as f64 + 6.0;
            let top = [q[0] - 12.0, q[1] - 10.0 - h];
            c.text_box(out, top, &lines, Some(0.92));
            out.push(Prim::Fill {
                pts: vec![[q[0] - 4.0, q[1] - 10.5], [q[0] + 6.0, q[1] - 10.5], q],
                alpha: 0.92,
                rgb: pr.text_background.as_deref().map(rgb_of),
            });
        }
        Kind::Pin => {
            let q = p[0];
            let head = [q[0], q[1] - 18.0];
            c.line(out, q, head);
            out.push(Prim::Stroke {
                pts: vec![head, head],
                width: Some(14.0),
                alpha: 1.0,
                rgb: None,
            });
            let lines: Vec<&str> = d.text.lines().collect();
            if !lines.is_empty() {
                c.text_box(out, [head[0] + 10.0, head[1] - 10.0], &lines, None);
            }
        }
        Kind::Signpost => {
            let q = p[0];
            let top = [q[0], q[1] - 44.0];
            c.line(out, q, top);
            let text = if d.text.trim().is_empty() {
                "Signpost".to_string()
            } else {
                d.text.clone()
            };
            c.label(
                out,
                [top[0], top[1] - 10.0],
                text,
                Align::Center,
                Some(Ink::Drawing),
            );
        }
        Kind::Flag => {
            let q = p[0];
            let top = [q[0], q[1] - 30.0];
            c.line(out, q, top);
            c.fill(
                out,
                vec![
                    top,
                    [top[0] + 18.0, top[1] + 1.0],
                    [top[0] + 18.0, top[1] + 11.0],
                    [top[0], top[1] + 12.0],
                ],
                1.0,
            );
            c.text(out, [top[0] + 24.0, top[1] + 6.0], Align::Left);
        }
        Kind::Table => {
            let rows: Vec<Vec<String>> = lines_of(d, "Item | Value\nEntry | \nStop | ")
                .iter()
                .map(|l| l.split('|').map(|c| c.trim().to_string()).collect())
                .collect();
            let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1);
            let k = c.font.px() / 12.0;
            let widths: Vec<f64> = (0..cols)
                .map(|j| {
                    let n = rows
                        .iter()
                        .map(|r| r.get(j).map_or(0, |s| s.chars().count()))
                        .max()
                        .unwrap_or(0);
                    7.0 * k * n.max(2) as f64 + 16.0
                })
                .collect();
            let rh = 20.0 * k;
            let q = p[0];
            let w: f64 = widths.iter().sum();
            let h = rh * rows.len() as f64;
            out.push(Prim::Fill {
                pts: rect(q, [q[0] + w, q[1] + h]),
                alpha: pr.fill_opacity.unwrap_or(0.85),
                rgb: Some(rgb_of(pr.text_background.as_deref().unwrap_or("#1e222d"))),
            });
            out.push(Prim::Fill {
                pts: rect(q, [q[0] + w, q[1] + rh]),
                alpha: 0.35,
                rgb: None,
            });
            outline(out, &rect(q, [q[0] + w, q[1] + h]), LineStyle::Solid);
            for i in 1..rows.len() {
                let y = q[1] + rh * i as f64;
                out.push(Prim::Stroke {
                    pts: vec![[q[0], y], [q[0] + w, y]],
                    width: Some(1.0),
                    alpha: 0.5,
                    rgb: None,
                });
            }
            let mut x = q[0];
            for (j, cw) in widths.iter().enumerate() {
                if j > 0 {
                    out.push(Prim::Stroke {
                        pts: vec![[x, q[1]], [x, q[1] + h]],
                        width: Some(1.0),
                        alpha: 0.5,
                        rgb: None,
                    });
                }
                for (i, r) in rows.iter().enumerate() {
                    if let Some(t) = r.get(j).filter(|t| !t.is_empty()) {
                        out.push(Prim::Label {
                            p: [x + 8.0, q[1] + rh * (i as f64 + 0.5)],
                            text: t.clone(),
                            align: Align::Left,
                            ink: Ink::Css("#e0e3eb".into()),
                            bg: None,
                            font: Font {
                                bold: i == 0 || c.font.bold,
                                ..c.font
                            },
                        });
                    }
                }
                x += cw;
            }
        }
        // Drawn by `channels`, `fibgann`, `patterns` (returned above).
        Kind::RegressionTrend
        | Kind::FlatChannel
        | Kind::DisjointChannel
        | Kind::Pitchfork
        | Kind::SchiffPitchfork
        | Kind::ModifiedSchiffPitchfork
        | Kind::InsidePitchfork
        | Kind::AnchoredVwap
        | Kind::FixedRangeVolumeProfile
        | Kind::AnchoredVolumeProfile
        | Kind::FibChannel
        | Kind::FibTimeZone
        | Kind::FibSpeedFan
        | Kind::TrendFibTime
        | Kind::FibCircles
        | Kind::FibSpiral
        | Kind::FibSpeedArcs
        | Kind::FibWedge
        | Kind::Pitchfan
        | Kind::GannBox
        | Kind::GannSquare
        | Kind::GannSquareFixed
        | Kind::GannFan
        | Kind::Xabcd
        | Kind::Cypher
        | Kind::Abcd
        | Kind::HeadShoulders
        | Kind::TrianglePattern
        | Kind::ThreeDrives
        | Kind::ElliottImpulse
        | Kind::ElliottCorrection
        | Kind::ElliottTriangle
        | Kind::ElliottDoubleCombo
        | Kind::ElliottTripleCombo
        | Kind::CyclicLines
        | Kind::TimeCycles
        | Kind::SineLine
        // Drawn by `extras` (returned above).
        | Kind::Sector
        | Kind::BarsPattern
        | Kind::GhostFeed
        | Kind::SupplyZone
        | Kind::DemandZone
        | Kind::IdeaBookmark
        | Kind::LongCall
        | Kind::ShortPut
        | Kind::LongPut
        | Kind::ShortCall
        | Kind::Straddle
        | Kind::Strangle
        | Kind::IronCondor
        | Kind::VerticalSpread => {}
        Kind::PriceRange | Kind::DateRange | Kind::DatePriceRange => {
            let (a, b) = (p[0], p[1]);
            c.fill(out, rect(a, b), 0.15);
            let (pa, pb) = (d.points[0], d.points[1]);
            let mut arrows = Vec::new();
            if d.kind != Kind::DateRange {
                let x = (a[0] + b[0]) / 2.0;
                arrows.push(([x, a[1]], [x, b[1]]));
            }
            if d.kind != Kind::PriceRange {
                let y = (a[1] + b[1]) / 2.0;
                arrows.push(([a[0], y], [b[0], y]));
            }
            for (from, to) in arrows {
                out.push(Prim::Line {
                    a: from,
                    b: to,
                    style: LineStyle::Solid,
                });
                arrowhead(out, from, to, 9.0);
            }
            let text = match d.kind {
                Kind::PriceRange => c.change(pa.price, pb.price),
                Kind::DateRange => c.span(pa.time, pb.time),
                _ => {
                    let mut t = format!(
                        "{} · {}",
                        c.change(pa.price, pb.price),
                        c.span(pa.time, pb.time)
                    );
                    let (t0, t1) = (pa.time.min(pb.time), pa.time.max(pb.time));
                    if let Some(vol) = v.volume_between(t0, t1) {
                        t = format!("{t} · Vol {}", compact(vol));
                    }
                    t
                }
            };
            let below = [(a[0] + b[0]) / 2.0, a[1].max(b[1]) + 14.0];
            c.label(out, below, text, Align::Center, Some(Ink::Drawing));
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
/// Fills count inside, apart from Fibonacci bands (so the chart under them pans).
pub fn touches(kind: Kind, prims: &[Prim], p: [f64; 2], tol: f64) -> bool {
    let interior = !matches!(kind, Kind::FibRetracement | Kind::FibExtension);
    prims.iter().any(|pr| match pr {
        Prim::Line { a, b, .. } => seg_dist(p, *a, *b) <= tol,
        Prim::Fill { pts, .. } => interior && inside(p, pts),
        Prim::Stroke { pts, width, .. } => {
            let r = tol + width.unwrap_or(0.0) as f64 / 2.0;
            pts.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= r)
                || (pts.len() == 1 && dist(p, pts[0]) <= r)
        }
        Prim::Label {
            p: q,
            text,
            align,
            font,
            ..
        } => {
            let [x0, y0, x1, y1] = label_box_font(*q, text, *align, *font);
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
    /// Where a stroke goes on before the start and after the end, so that see-through
    /// strokes do not double up at the joints: see `speedycharts_render::Segment`.
    pub cuts: [f32; 2],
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
    pub font: Font,
    /// Typed by the user (text, notes, tables): never moved to make room.
    pub fixed: bool,
}

impl Text {
    /// Estimated box: (left, right, half height), in CSS px.
    fn extent(&self) -> (f32, f32, f32) {
        let px = self.font.px() as f32;
        let pad = if self.background.is_some() { 8.0 } else { 2.0 };
        let w = self.text.chars().count() as f32 * px * 0.6 + pad;
        let (l, r) = match self.align {
            Align::Left => (self.x, self.x + w),
            Align::Right => (self.x - w, self.x),
            Align::Center => (self.x - w / 2.0, self.x + w / 2.0),
        };
        (
            l,
            r,
            (px + if self.background.is_some() { 6.0 } else { 3.0 }) / 2.0,
        )
    }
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
        let ink = |i: &Ink| match i {
            Ink::Drawing => d.color.clone(),
            Ink::OnBox => text_on_box.to_string(),
            Ink::Css(s) => s.clone(),
        };
        for pr in prims {
            match pr {
                Prim::Line { a, b, style } => self.segs.push(Seg {
                    a: f(*a),
                    b: f(*b),
                    width,
                    dash: match style {
                        LineStyle::Solid => 0.0,
                        LineStyle::Dashed => 4.0 + 2.0 * width,
                        LineStyle::Dotted => width.max(1.5),
                    },
                    cuts: [0.0; 2],
                    color,
                }),
                Prim::Stroke {
                    pts,
                    width: w,
                    alpha,
                    rgb,
                } => {
                    let base = rgb.unwrap_or([color[0], color[1], color[2]]);
                    let c = [base[0], base[1], base[2], *alpha];
                    let w = w.map_or(width, |w| w + if emph { 1.0 } else { 0.0 });
                    let mut pts: Vec<[f32; 2]> = pts.iter().map(|&p| f(p)).collect();
                    pts.dedup();
                    if pts.len() == 1 {
                        self.segs.push(Seg {
                            a: pts[0],
                            b: pts[0],
                            width: w,
                            dash: 0.0,
                            cuts: [0.0; 2],
                            color: c,
                        });
                    }
                    let dir: Vec<f32> = pts
                        .windows(2)
                        .map(|s| (s[1][1] - s[0][1]).atan2(s[1][0] - s[0][0]))
                        .collect();
                    // Half the turn at the joint after segment `i`.
                    let half = |i: usize| {
                        use std::f32::consts::{PI, TAU};
                        ((dir[i + 1] - dir[i] + PI).rem_euclid(TAU) - PI) / 2.0
                    };
                    for (i, s) in pts.windows(2).enumerate() {
                        self.segs.push(Seg {
                            a: s[0],
                            b: s[1],
                            width: w,
                            dash: 0.0,
                            cuts: [
                                if i > 0 { 10.0 - half(i - 1) } else { 0.0 },
                                if i + 1 < dir.len() {
                                    10.0 + half(i)
                                } else {
                                    0.0
                                },
                            ],
                            color: c,
                        });
                    }
                }
                Prim::Fill { pts, alpha, rgb } => {
                    let base = rgb.unwrap_or([color[0], color[1], color[2]]);
                    let c = [
                        base[0],
                        base[1],
                        base[2],
                        (alpha * if emph { 1.3 } else { 1.0 }).min(1.0),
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
                    ink: i,
                    bg,
                    font,
                } => self.texts.push(Text {
                    x: p[0] as f32,
                    y: p[1] as f32,
                    text: text.clone(),
                    align: *align,
                    color: ink(i),
                    background: bg.as_ref().map(ink),
                    font: *font,
                    fixed: d.kind.info().caps & crate::registry::cap::ASK != 0,
                }),
            }
        }
    }

    /// Moves labels that would overlap apart vertically: each colliding group
    /// is stacked, then centred on where its labels wanted to be. Labels the
    /// user typed stay put.
    pub fn declutter(&mut self) {
        let n = self.texts.len();
        if !(2..=600).contains(&n) {
            return;
        }
        let ext: Vec<(f32, f32, f32)> = self.texts.iter().map(Text::extent).collect();
        let want: Vec<f32> = self.texts.iter().map(|t| t.y).collect();
        let mut order: Vec<usize> = (0..n).filter(|&i| !self.texts[i].fixed).collect();
        order.sort_by(|&a, &b| want[a].total_cmp(&want[b]));
        let mut group: Vec<usize> = (0..n).collect();
        fn root(g: &mut [usize], mut i: usize) -> usize {
            while g[i] != i {
                g[i] = g[g[i]];
                i = g[i];
            }
            i
        }
        let mut y = want.clone();
        let mut placed: Vec<usize> = Vec::with_capacity(n);
        for &i in &order {
            let (l, r, h) = ext[i];
            // Push down past every placed label it overlaps, until clear.
            for _ in 0..placed.len() + 1 {
                let hit = placed.iter().copied().find(|&j| {
                    let (lj, rj, hj) = ext[j];
                    l < rj && lj < r && (y[i] - y[j]).abs() < h + hj
                });
                let Some(j) = hit else { break };
                y[i] = y[j] + h + ext[j].2;
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
            placed.push(i);
        }
        // Centre each group on its labels' wanted positions.
        let mut shift = vec![(0.0f32, 0u32); n];
        for &i in &order {
            let g = root(&mut group, i);
            shift[g].0 += y[i] - want[i];
            shift[g].1 += 1;
        }
        for &i in &order {
            let g = root(&mut group, i);
            let (s, k) = shift[g];
            self.texts[i].y = y[i] - s / k as f32;
        }
    }

    /// Edit handles at the anchors of a selected drawing (none on freehand strokes).
    pub fn handles(&mut self, d: &Drawing, v: &dyn View, background: [f32; 4]) {
        if d.kind.freehand() {
            return;
        }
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
                    cuts: [0.0; 2],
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
            color: "#0891b2".into(),
            width: 1.5,
            dashed: false,
            text: String::new(),
            layer: 0,
            params: Default::default(),
        }
    }

    #[test]
    fn every_tool_builds_and_can_be_hit() {
        for kind in Kind::all() {
            let n = kind.anchors().unwrap_or(3);
            let pts = [
                (100.0, 100.0),
                (300.0, 200.0),
                (400.0, 150.0),
                (450.0, 230.0),
                (500.0, 170.0),
                (550.0, 250.0),
                (600.0, 190.0),
            ];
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
                Prim::Stroke { pts, .. } => touches(kind, &out, pts[0], 4.0),
            });
            assert!(hit, "{kind:?}");
            // Far away is not.
            assert!(
                !touches(kind, &out, [790.0, 495.0], 4.0)
                    || matches!(
                        kind,
                        Kind::ExtendedLine | Kind::HorizontalLine | Kind::Ray | Kind::HorizontalRay
                    ),
                "{kind:?}"
            );
            let mut scene = Scene::default();
            scene.add(&d, &out, false, "#ffffff");
            scene.handles(&d, &Flat, [0.0; 4]);
            assert_eq!(scene.tris.len() % 3, 0);
        }
    }

    #[test]
    fn concave_polygons_fill_exactly() {
        // An L shape: area 3 squares of 100.
        let l = [
            [0.0, 0.0],
            [200.0, 0.0],
            [200.0, 100.0],
            [100.0, 100.0],
            [100.0, 200.0],
            [0.0, 200.0],
        ];
        let tris = triangulate(&l);
        assert_eq!(tris.len(), 4);
        let area: f64 = tris
            .iter()
            .map(|[a, b, c]| {
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum();
        assert!((area - 30_000.0).abs() < 1e-6);
        // The notch is not inside.
        let mut d = drawing(1, Kind::Polyline, &[(100.0, 100.0)]);
        d.points = l.iter().map(|&q| Flat.screen_anchor(q)).collect();
        d.params.closed = true;
        let mut out = Vec::new();
        prims(&d, &Flat, &mut out);
        assert!(touches(d.kind, &out, [50.0, 150.0], 4.0));
        assert!(!touches(d.kind, &out, [150.0, 150.0], 4.0));
    }

    #[test]
    fn position_labels_size_the_trade() {
        // Entry 200, target 300, stop 150 (prices are 500 - y).
        let mut d = drawing(
            1,
            Kind::LongPosition,
            &[(100.0, 300.0), (300.0, 200.0), (300.0, 350.0)],
        );
        d.params.risk = Some(crate::model::Risk {
            account: 10_000.0,
            risk_pct: 2.0,
            lot: 1.0,
            qty: 0.0,
        });
        let mut out = Vec::new();
        prims(&d, &Flat, &mut out);
        let texts: Vec<String> = out
            .iter()
            .filter_map(|p| match p {
                Prim::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        // Risk 200 / stop distance 50 = 4 units; R:R 100/50.
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Qty 4") && t.contains("R:R 2.00")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("Target 300.00") && t.ends_with("+400.00")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.starts_with("Stop 150.00") && t.ends_with("−200.00")),
            "{texts:?}"
        );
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

#[cfg(test)]
mod declutter_tests {
    use super::*;

    fn t(x: f32, y: f32, s: &str, fixed: bool) -> Text {
        Text {
            x,
            y,
            text: s.into(),
            align: Align::Left,
            color: String::new(),
            background: None,
            font: Font::default(),
            fixed,
        }
    }

    #[test]
    fn colliding_labels_stack_around_where_they_wanted_to_be() {
        let mut s = Scene {
            texts: vec![
                t(800.0, 100.0, "VAH 1,325.07", false),
                t(800.0, 102.0, "POC 1,308.56", false),
                t(805.0, 104.0, "VWAP 1,274.41", false),
                // Far away: untouched.
                t(100.0, 100.0, "0.5 (1,278.22)", false),
                // Typed by the user: never moved, even when overlapped.
                t(800.0, 300.0, "my note", true),
                t(800.0, 300.0, "R² 0.30", false),
            ],
            ..Scene::default()
        };
        s.declutter();
        let y: Vec<f32> = s.texts.iter().map(|t| t.y).collect();
        // Stacked 15 px apart (12 px font + 3), centred on the mean 102.
        assert!(
            (y[0] - 87.0).abs() < 0.01
                && (y[1] - 102.0).abs() < 0.01
                && (y[2] - 117.0).abs() < 0.01,
            "{y:?}"
        );
        assert_eq!(y[3], 100.0);
        assert_eq!(y[4], 300.0);
        assert_eq!(y[5], 300.0, "nothing movable to collide with");
    }

    #[test]
    fn a_strokes_segments_share_the_line_halfway_through_each_joint() {
        let mut sc = Scene::default();
        let pts = vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
        ];
        let pr = Prim::Stroke {
            pts,
            width: Some(6.0),
            alpha: 0.3,
            rgb: None,
        };
        sc.add(
            &crate::geometry::tests::drawing(1, Kind::Highlighter, &[]),
            &[pr],
            false,
            "#fff",
        );
        assert_eq!(sc.segs.len(), 3, "a repeated point makes no segment");
        // The same direction seen from both sides of the joint.
        for (a, b) in [(0, 1), (1, 2)] {
            let dir = |s: &Seg| (s.b[1] - s.a[1]).atan2(s.b[0] - s.a[0]);
            let (a, b) = (&sc.segs[a], &sc.segs[b]);
            let (p, q) = (dir(a) + a.cuts[1] - 10.0, dir(b) + b.cuts[0] - 10.0);
            assert!((p.sin() - q.sin()).abs() < 1e-5 && (p.cos() - q.cos()).abs() < 1e-5);
        }
        assert_eq!((sc.segs[0].cuts[0], sc.segs[2].cuts[1]), (0.0, 0.0));
    }

    #[test]
    fn saved_numbers_come_back_exactly() {
        for i in 0..2000 {
            let v = 100.0 + (i as f64 * 0.7153).sin() * 37.123456789;
            let s = serde_json::to_string(&v).unwrap();
            assert_eq!(serde_json::from_str::<f64>(&s).unwrap(), v);
        }
    }
}
