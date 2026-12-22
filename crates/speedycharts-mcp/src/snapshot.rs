//! Chart snapshots as PNG, drawn on the CPU (no GPU or window needed): candles, volume,
//! overlay indicators, lower-pane indicators, price levels, axes and a legend. Text uses
//! a built-in 5x7 bitmap font, so there are no font files or system dependencies.

use crate::data::Series;
use speedycharts_model::time::Date;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, StrokeDash, Transform};

pub struct Theme {
    bg: Color,
    grid: Color,
    text: Color,
    up: Color,
    down: Color,
}

pub fn theme(name: &str) -> Theme {
    if name.eq_ignore_ascii_case("light") {
        Theme {
            bg: hex("#ffffff"),
            grid: hex("#e0e3eb"),
            text: hex("#131722"),
            up: hex("#089981"),
            down: hex("#f23645"),
        }
    } else {
        Theme {
            bg: hex("#131722"),
            grid: hex("#2a2e39"),
            text: hex("#b2b5be"),
            up: hex("#26a69a"),
            down: hex("#ef5350"),
        }
    }
}

/// `#rrggbb` (grey if malformed).
pub fn hex(s: &str) -> Color {
    let s = s.trim().trim_start_matches('#');
    let p = |i: usize| s.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    match (s.len(), p(0), p(2), p(4)) {
        (6, Some(r), Some(g), Some(b)) => Color::from_rgba8(r, g, b, 255),
        _ => Color::from_rgba8(120, 123, 134, 255),
    }
}

fn alpha(c: Color, a: f32) -> Color {
    let mut c = c;
    c.set_alpha(a);
    c
}

/// A line series on a pane (an indicator output).
pub struct Line {
    pub label: String,
    pub color: Color,
    pub values: Vec<f64>,
    pub histogram: bool,
}

/// A lower pane: lines over the same bars, guide levels and an optional fixed range.
pub struct Pane {
    pub title: String,
    pub lines: Vec<Line>,
    pub levels: Vec<f64>,
    pub range: Option<(f64, f64)>,
}

pub struct Level {
    pub price: f64,
    pub label: String,
    pub color: Color,
}

pub struct Spec<'a> {
    pub series: &'a Series,
    /// Bars `a..b` of the series.
    pub a: usize,
    pub b: usize,
    pub width: u32,
    pub height: u32,
    pub theme: Theme,
    /// Overlay lines, values aligned with bars `a..b`.
    pub overlays: Vec<Line>,
    pub panes: Vec<Pane>,
    pub levels: Vec<Level>,
    pub volume: bool,
}

const PAD_L: f32 = 8.0;
const AXIS_R: f32 = 84.0;
const TOP: f32 = 34.0;
const AXIS_B: f32 = 24.0;
const SCALE: f32 = 2.0;

pub fn render(s: &Spec) -> Result<Vec<u8>, String> {
    let (w, h) = (s.width.clamp(320, 3000), s.height.clamp(200, 2000));
    let mut px = Pixmap::new(w, h).ok_or("could not allocate the image")?;
    px.fill(s.theme.bg);
    let (wf, hf) = (w as f32, h as f32);
    let plot_r = wf - AXIS_R;
    let body_h = hf - TOP - AXIS_B;
    let pane_h = if s.panes.is_empty() {
        0.0
    } else {
        (body_h * 0.22).max(60.0)
    };
    let price_h = body_h - pane_h * s.panes.len() as f32;
    if price_h < 80.0 {
        return Err("the image is too small for that many panes".into());
    }
    let n = s.b - s.a;
    let bars = &s.series.bars;
    let slot = (plot_r - PAD_L) / n.max(1) as f32;
    let x_of = |i: usize| PAD_L + slot * (i as f32 + 0.5);

    // Price range: candles, overlays and levels.
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in s.a..s.b {
        lo = lo.min(bars.low[i]);
        hi = hi.max(bars.high[i]);
    }
    for l in &s.overlays {
        for &v in l.values.iter().filter(|v| v.is_finite()) {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    for l in &s.levels {
        lo = lo.min(l.price);
        hi = hi.max(l.price);
    }
    if !lo.is_finite() {
        return Err("no bars in that range".into());
    }
    if hi - lo < 1e-9 {
        hi += 1.0;
        lo -= 1.0;
    }
    let padv = (hi - lo) * 0.06;
    let (lo, hi) = (lo - padv, hi + padv);
    let (p_top, p_bot) = (TOP, TOP + price_h);
    let y_of = |v: f64| p_bot - ((v - lo) / (hi - lo)) as f32 * (p_bot - p_top);

    // Grid and price axis.
    let ticks = nice_ticks(lo, hi, (price_h / 70.0).max(3.0) as usize);
    let dec = decimals(&ticks);
    // Price tags (last close, levels) hide the axis labels under them.
    let tags: Vec<f32> = std::iter::once(bars.close[s.b - 1])
        .chain(s.levels.iter().map(|l| l.price))
        .map(&y_of)
        .collect();
    for &t in &ticks {
        let y = y_of(t).round() + 0.5;
        hline(&mut px, PAD_L, plot_r, y, s.theme.grid, 1.0, false);
        if tags.iter().all(|ty| (ty - y).abs() > 16.0) {
            text(
                &mut px,
                &format!("{t:.dec$}"),
                plot_r + 6.0,
                y - 7.0,
                s.theme.text,
                SCALE,
            );
        }
    }
    vline(&mut px, plot_r + 0.5, TOP, hf - AXIS_B, s.theme.grid);

    // Volume along the bottom of the price pane.
    if s.volume {
        let vmax = (s.a..s.b).map(|i| bars.volume[i]).fold(0.0, f64::max);
        if vmax > 0.0 {
            let vh = price_h * 0.18;
            for i in s.a..s.b {
                let up = bars.close[i] >= bars.open[i];
                let hgt = (bars.volume[i] / vmax) as f32 * vh;
                let c = alpha(if up { s.theme.up } else { s.theme.down }, 0.28);
                let bw = (slot * 0.7).max(1.0);
                rect(&mut px, x_of(i - s.a) - bw / 2.0, p_bot - hgt, bw, hgt, c);
            }
        }
    }

    // Candles (or a close line when they would be under 2 px wide).
    if slot >= 2.0 {
        for i in s.a..s.b {
            let up = bars.close[i] >= bars.open[i];
            let c = if up { s.theme.up } else { s.theme.down };
            let x = x_of(i - s.a);
            let xw = x.round() + 0.5;
            line(
                &mut px,
                &[(xw, y_of(bars.high[i])), (xw, y_of(bars.low[i]))],
                c,
                1.0,
                false,
            );
            let bw = (slot * 0.7).max(1.0);
            let (y1, y2) = (
                y_of(bars.open[i].max(bars.close[i])),
                y_of(bars.open[i].min(bars.close[i])),
            );
            rect(&mut px, x - bw / 2.0, y1, bw, (y2 - y1).max(1.0), c);
        }
    } else {
        let pts: Vec<(f32, f32)> = (s.a..s.b)
            .map(|i| (x_of(i - s.a), y_of(bars.close[i])))
            .collect();
        line(&mut px, &pts, s.theme.up, 1.5, false);
    }

    for l in &s.overlays {
        poly(&mut px, &l.values, &x_of, &y_of, l.color, 1.6);
    }
    for l in &s.levels {
        let y = y_of(l.price);
        hline(&mut px, PAD_L, plot_r, y, l.color, 1.2, true);
        let lab = format!("{:.dec$}", l.price);
        let lw = text_w(&lab, SCALE) + 8.0;
        rect(
            &mut px,
            plot_r + 1.0,
            y - 9.0,
            lw.max(AXIS_R - 2.0),
            18.0,
            l.color,
        );
        text(&mut px, &lab, plot_r + 5.0, y - 7.0, Color::WHITE, SCALE);
        if !l.label.is_empty() {
            let lw = text_w(&l.label, SCALE);
            text(
                &mut px,
                &l.label,
                plot_r - lw - 6.0,
                y - 18.0,
                l.color,
                SCALE,
            );
        }
    }
    // Last close marker.
    let last = bars.close[s.b - 1];
    let up = s.b < 2 || last >= bars.close[s.b - 2];
    let lc = if up { s.theme.up } else { s.theme.down };
    let y = y_of(last);
    hline(&mut px, PAD_L, plot_r, y, alpha(lc, 0.6), 1.0, true);
    rect(&mut px, plot_r + 1.0, y - 9.0, AXIS_R - 2.0, 18.0, lc);
    text(
        &mut px,
        &format!("{last:.dec$}"),
        plot_r + 5.0,
        y - 7.0,
        Color::WHITE,
        SCALE,
    );

    // Lower panes.
    let mut top = p_bot;
    for pane in &s.panes {
        let (pt, pb) = (top + 6.0, top + pane_h);
        hline(&mut px, PAD_L, wf, top + 0.5, s.theme.grid, 1.0, false);
        let (mut a, mut b) = pane.range.unwrap_or((f64::INFINITY, f64::NEG_INFINITY));
        if pane.range.is_none() {
            for l in &pane.lines {
                for &v in l.values.iter().filter(|v| v.is_finite()) {
                    a = a.min(v);
                    b = b.max(v);
                }
            }
            if l_hist(pane) {
                a = a.min(0.0);
                b = b.max(0.0);
            }
        }
        if !a.is_finite() {
            (a, b) = (0.0, 1.0);
        }
        if b - a < 1e-12 {
            b += 1.0;
        }
        let yp = |v: f64| pb - ((v - a) / (b - a)) as f32 * (pb - pt - 4.0);
        let pt_ticks = if pane.levels.is_empty() {
            nice_ticks(a, b, 3)
        } else {
            pane.levels.clone()
        };
        let pdec = decimals(&pt_ticks);
        for &t in &pt_ticks {
            hline(
                &mut px,
                PAD_L,
                plot_r,
                yp(t).round() + 0.5,
                s.theme.grid,
                1.0,
                !pane.levels.is_empty(),
            );
            text(
                &mut px,
                &format!("{t:.pdec$}"),
                plot_r + 6.0,
                yp(t) - 7.0,
                s.theme.text,
                SCALE,
            );
        }
        for l in &pane.lines {
            if l.histogram {
                let z = yp(0.0);
                for (k, &v) in l.values.iter().enumerate().filter(|(_, v)| v.is_finite()) {
                    let y = yp(v);
                    let bw = (slot * 0.6).max(1.0);
                    let c = if v >= 0.0 {
                        alpha(s.theme.up, 0.7)
                    } else {
                        alpha(s.theme.down, 0.7)
                    };
                    rect(
                        &mut px,
                        x_of(k) - bw / 2.0,
                        y.min(z),
                        bw,
                        (y - z).abs().max(1.0),
                        c,
                    );
                }
            } else {
                poly(&mut px, &l.values, &x_of, &yp, l.color, 1.5);
            }
        }
        let mut x = PAD_L + 4.0;
        if pane.lines.len() > 1 {
            x = text(&mut px, &pane.title, x, pt, s.theme.text, SCALE) + 12.0;
        }
        for l in &pane.lines {
            if let Some(v) = l.values.iter().rev().find(|v| v.is_finite()) {
                x = text(
                    &mut px,
                    &format!("{} {v:.2}", l.label),
                    x,
                    pt,
                    l.color,
                    SCALE,
                ) + 12.0;
            }
        }
        top += pane_h;
    }

    // Time axis.
    let ser = s.series;
    let labels = ((plot_r - PAD_L) / 150.0).max(2.0) as usize;
    let step = (n / labels).max(1);
    let mut k = step / 2;
    while k < n {
        let t = bars.time[s.a + k];
        let d = Date::from_unix(t, ser.utc_offset);
        let lab = if ser.intraday() {
            let prev =
                (k >= step).then(|| Date::from_unix(bars.time[s.a + k - step], ser.utc_offset));
            // The date where the day changes, else the time.
            if prev == Some(d) {
                speedycharts_model::time::hhmm(t, ser.utc_offset)
            } else {
                format!("{} {}", d.day, d.month_name())
            }
        } else {
            format!("{} {} {}", d.day, d.month_name(), d.year % 100)
        };
        let x = x_of(k);
        vline(
            &mut px,
            x.round() + 0.5,
            hf - AXIS_B,
            hf - AXIS_B + 4.0,
            s.theme.text,
        );
        let lw = text_w(&lab, SCALE);
        text(
            &mut px,
            &lab,
            (x - lw / 2.0).clamp(PAD_L, plot_r - lw),
            hf - AXIS_B + 7.0,
            s.theme.text,
            SCALE,
        );
        k += step;
    }

    // Legend: symbol, interval, last bar, overlays.
    let i = s.b - 1;
    let chg = if i > 0 {
        (bars.close[i] / bars.close[i - 1] - 1.0) * 100.0
    } else {
        0.0
    };
    let head = format!(
        "{} {} {}",
        ser.symbol,
        ser.timeframe,
        if ser.exchange.is_empty() {
            &ser.source
        } else {
            &ser.exchange
        }
    );
    let mut x = text(&mut px, &head, PAD_L + 4.0, 9.0, s.theme.text, SCALE) + 14.0;
    let ohlc = format!(
        "O {:.dec$} H {:.dec$} L {:.dec$} C {:.dec$} {:+.2}%",
        bars.open[i], bars.high[i], bars.low[i], bars.close[i], chg
    );
    x = text(
        &mut px,
        &ohlc,
        x,
        9.0,
        if chg >= 0.0 { s.theme.up } else { s.theme.down },
        SCALE,
    ) + 14.0;
    for l in &s.overlays {
        if x > plot_r - 60.0 {
            break;
        }
        x = text(&mut px, &l.label, x, 9.0, l.color, SCALE) + 12.0;
    }
    px.encode_png()
        .map_err(|e| format!("could not encode the PNG: {e}"))
}

fn l_hist(p: &Pane) -> bool {
    p.lines.iter().any(|l| l.histogram)
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

fn rect(px: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, c: Color) {
    if let Some(r) = Rect::from_xywh(x, y, w.max(0.5), h.max(0.5)) {
        let mut p = paint(c);
        p.anti_alias = false;
        px.fill_rect(r, &p, Transform::identity(), None);
    }
}

fn line(px: &mut Pixmap, pts: &[(f32, f32)], c: Color, width: f32, dashed: bool) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    let Some(path) = pb.finish() else { return };
    let stroke = Stroke {
        width,
        dash: if dashed {
            StrokeDash::new(vec![6.0, 4.0], 0.0)
        } else {
            None
        },
        ..Stroke::default()
    };
    px.stroke_path(&path, &paint(c), &stroke, Transform::identity(), None);
}

fn hline(px: &mut Pixmap, x0: f32, x1: f32, y: f32, c: Color, w: f32, dashed: bool) {
    line(px, &[(x0, y), (x1, y)], c, w, dashed);
}

fn vline(px: &mut Pixmap, x: f32, y0: f32, y1: f32, c: Color) {
    line(px, &[(x, y0), (x, y1)], c, 1.0, false);
}

/// A line through finite values; NaN breaks it.
fn poly(
    px: &mut Pixmap,
    vals: &[f64],
    x_of: &dyn Fn(usize) -> f32,
    y_of: &dyn Fn(f64) -> f32,
    c: Color,
    w: f32,
) {
    let mut run: Vec<(f32, f32)> = Vec::new();
    for (k, &v) in vals.iter().enumerate() {
        if v.is_finite() {
            run.push((x_of(k), y_of(v)));
        } else {
            line(px, &run, c, w, false);
            run.clear();
        }
    }
    line(px, &run, c, w, false);
}

/// About `want` round tick values covering `lo..hi`.
pub fn nice_ticks(lo: f64, hi: f64, want: usize) -> Vec<f64> {
    let raw = (hi - lo) / want.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|&s| s >= raw)
        .unwrap_or(10.0 * mag);
    let mut t = (lo / step).ceil() * step;
    let mut out = Vec::new();
    while t <= hi + step * 1e-9 && out.len() < 50 {
        out.push(if t.abs() < step * 1e-9 { 0.0 } else { t });
        t += step;
    }
    out
}

/// Decimals that show the ticks' differences.
fn decimals(ticks: &[f64]) -> usize {
    let step = if ticks.len() > 1 {
        (ticks[1] - ticks[0]).abs()
    } else {
        1.0
    };
    if step >= 1.0 {
        0
    } else {
        ((-step.log10()).ceil() as usize + 1).min(6)
    }
}

// ---- 5x7 bitmap font ----

const GLYPHS: &[(char, [u8; 7])] = &[
    ('0', [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
    ('1', [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
    ('2', [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F]),
    ('3', [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E]),
    ('4', [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
    ('5', [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
    ('6', [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
    ('7', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
    ('8', [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
    ('9', [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
    ('A', [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
    ('B', [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
    ('C', [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
    ('D', [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C]),
    ('E', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
    ('F', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
    ('G', [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
    ('H', [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
    ('I', [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
    ('J', [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C]),
    ('K', [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
    ('L', [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
    ('M', [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11]),
    ('N', [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11]),
    ('O', [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
    ('P', [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
    ('Q', [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
    ('R', [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
    ('S', [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
    ('T', [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
    ('U', [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
    ('V', [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
    ('W', [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A]),
    ('X', [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
    ('Y', [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04]),
    ('Z', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
    ('.', [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C]),
    (',', [0x00, 0x00, 0x00, 0x00, 0x0C, 0x04, 0x08]),
    ('-', [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00]),
    ('+', [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00]),
    (':', [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00]),
    ('/', [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x00]),
    ('%', [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03]),
    ('(', [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02]),
    (')', [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08]),
    ('=', [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00]),
    ('&', [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D]),
    ('#', [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A]),
    ('_', [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F]),
    ('?', UNKNOWN),
    ('·', [0x00, 0x00, 0x00, 0x0C, 0x0C, 0x00, 0x00]),
    ('°', [0x0C, 0x12, 0x12, 0x0C, 0x00, 0x00, 0x00]),
    ('\'', [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00]),
    ('²', [0x0C, 0x02, 0x04, 0x0E, 0x00, 0x00, 0x00]),
    (' ', [0x00; 7]),
];

/// A question mark.
const UNKNOWN: [u8; 7] = [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04];

fn glyph(c: char) -> [u8; 7] {
    let c = c.to_ascii_uppercase();
    GLYPHS
        .iter()
        .find(|(g, _)| *g == c)
        .map_or(UNKNOWN, |(_, b)| *b)
}

pub fn text_w(s: &str, scale: f32) -> f32 {
    s.chars().count() as f32 * 6.0 * scale
}

/// Draw `s` with its top-left at (x, y); returns the x after it.
pub fn text(px: &mut Pixmap, s: &str, x: f32, y: f32, c: Color, scale: f32) -> f32 {
    let mut pb = PathBuilder::new();
    let mut cx = x.round();
    let y = y.round();
    for ch in s.chars() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (0x10 >> col) != 0
                    && let Some(r) = Rect::from_xywh(
                        cx + col as f32 * scale,
                        y + row as f32 * scale,
                        scale,
                        scale,
                    )
                {
                    pb.push_rect(r);
                }
            }
        }
        cx += 6.0 * scale;
    }
    if let Some(path) = pb.finish() {
        let mut p = paint(c);
        p.anti_alias = false;
        px.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
    }
    cx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_are_round_and_cover_the_range() {
        assert_eq!(
            nice_ticks(1203.0, 1297.0, 5),
            vec![1220.0, 1240.0, 1260.0, 1280.0]
        );
        assert_eq!(
            nice_ticks(0.0, 100.0, 4),
            vec![0.0, 25.0, 50.0, 75.0, 100.0]
        );
        assert_eq!(decimals(&[0.5, 1.0]), 2);
        assert_eq!(decimals(&[100.0, 200.0]), 0);
    }

    #[test]
    fn every_glyph_is_five_bits_wide_and_unknowns_are_question_marks() {
        assert!(GLYPHS.iter().all(|(_, g)| g.iter().all(|r| *r < 0x20)));
        assert_eq!(glyph('~'), glyph('?'));
        assert_eq!(glyph('a'), glyph('A'));
    }

    #[test]
    fn hex_colors() {
        assert_eq!(hex("#ff0000"), Color::from_rgba8(255, 0, 0, 255));
        assert_eq!(hex("nope"), Color::from_rgba8(120, 123, 134, 255));
    }
}
