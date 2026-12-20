//! M5b P2 drawing tools: projections (sector, bars pattern, ghost feed),
//! auto-mitigating supply/demand zones, local idea bookmark cards, and
//! single-leg options strategy markers.

use std::f64::consts::TAU;

use crate::geometry::{Align, Ctx, Font, GREEN, Ink, Prim, RED, rgb_of};
use crate::model::{Anchor, Kind, LineStyle};

fn rect_pts(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn fill_rgb(out: &mut Vec<Prim>, pts: Vec<[f64; 2]>, alpha: f32, hex: &str) {
    out.push(Prim::Fill {
        pts,
        alpha,
        rgb: Some(rgb_of(hex)),
    });
}

fn stroke_line(out: &mut Vec<Prim>, a: [f64; 2], b: [f64; 2], rgb: [f32; 3], width: f32, alpha: f32) {
    out.push(Prim::Stroke {
        pts: vec![a, b],
        width: Some(width),
        alpha,
        rgb: Some(rgb),
    });
}

/// Emit primitives for M5b P2 kinds; returns `false` for all other kinds.
pub(crate) fn prims(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) -> bool {
    match c.d.kind {
        Kind::Sector => sector(c, p, out),
        Kind::BarsPattern => bars_pattern(c, p, out),
        Kind::GhostFeed => ghost_feed(c, p, out),
        Kind::SupplyZone => zone(c, p, out, true),
        Kind::DemandZone => zone(c, p, out, false),
        Kind::IdeaBookmark => idea_bookmark(c, p, out),
        Kind::LongCall => option_marker(c, p, out, "LC", "Long Call", GREEN, true, true),
        Kind::ShortPut => option_marker(c, p, out, "SP", "Short Put", GREEN, false, false),
        Kind::LongPut => option_marker(c, p, out, "LP", "Long Put", RED, true, false),
        Kind::ShortCall => option_marker(c, p, out, "SC", "Short Call", RED, false, true),
        Kind::Straddle => straddle(c, p, out),
        Kind::Strangle => strangle(c, p, out),
        Kind::IronCondor => iron_condor(c, p, out),
        Kind::VerticalSpread => vertical_spread(c, p, out),
        _ => return false,
    }
    true
}

/// Angular sector defined by center `p[0]` and two rays through `p[1]` and `p[2]`.
fn sector(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    let o = p[0];
    let a = p[1];
    let r = (a[0] - o[0]).hypot(a[1] - o[1]);
    if r < 1e-6 {
        return;
    }
    c.line(out, o, a);
    if p.len() < 3 {
        return;
    }
    let b = p[2];
    let ang1 = (a[1] - o[1]).atan2(a[0] - o[0]);
    let ang2 = (b[1] - o[1]).atan2(b[0] - o[0]);
    let mut sweep = ang2 - ang1;
    if sweep > std::f64::consts::PI {
        sweep -= TAU;
    } else if sweep < -std::f64::consts::PI {
        sweep += TAU;
    }
    let b_on_arc = [o[0] + r * ang2.cos(), o[1] + r * ang2.sin()];
    c.line(out, o, b_on_arc);

    let steps = 28;
    let mut poly = Vec::with_capacity(steps + 2);
    poly.push(o);
    let mut arc = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let ang = ang1 + sweep * (i as f64 / steps as f64);
        let pt = [o[0] + r * ang.cos(), o[1] + r * ang.sin()];
        poly.push(pt);
        arc.push(pt);
    }
    c.fill(out, poly, 0.14);
    out.push(Prim::Stroke {
        pts: arc,
        width: None,
        alpha: 1.0,
        rgb: None,
    });
    let mid = ang1 + sweep * 0.5;
    let lp = [o[0] + (r * 0.6 + 10.0) * mid.cos(), o[1] + (r * 0.6 + 10.0) * mid.sin()];
    c.label(
        out,
        lp,
        format!("{:.1}°", sweep.abs().to_degrees()),
        Align::Center,
        None,
    );
}

/// Copies historical bars between anchor 0 and 1 and projects them forward from anchor 1.
fn bars_pattern(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    let (a0, a1) = (c.d.points[0], c.d.points[1]);
    let (t0, t1) = (a0.time.min(a1.time), a0.time.max(a1.time));
    let span_x = (p[1][0] - p[0][0]).abs();

    // Source selection frame.
    let top_y = p[0][1].min(p[1][1]);
    let bot_y = p[0][1].max(p[1][1]);
    c.fill(out, rect_pts([p[0][0], top_y], [p[1][0], bot_y]), 0.06);
    for seg in [
        ([p[0][0], top_y], [p[1][0], top_y]),
        ([p[1][0], top_y], [p[1][0], bot_y]),
        ([p[1][0], bot_y], [p[0][0], bot_y]),
        ([p[0][0], bot_y], [p[0][0], top_y]),
    ] {
        out.push(Prim::Line {
            a: seg.0,
            b: seg.1,
            style: LineStyle::Dashed,
        });
    }

    let Some(bars) = c.v.bars_in(t0, t1) else {
        c.label(out, [(p[0][0] + p[1][0]) * 0.5, top_y - 10.0], "Bars pattern".into(), Align::Center, None);
        return;
    };
    let n = bars.len();
    if n < 2 {
        c.label(out, [(p[0][0] + p[1][0]) * 0.5, top_y - 10.0], "Bars pattern".into(), Align::Center, None);
        return;
    }
    let base_t = bars.time[0] as f64;
    let base_c = bars.close[0];
    let dst_t0 = t1;
    let dst_x0 = c.v.to_screen(Anchor { time: dst_t0, price: bars.close[n - 1] })[0];
    let dst_price0 = bars.close[n - 1];
    let dt_total = (bars.time[n - 1] as f64 - base_t).max(1.0);
    let step_w = (span_x / n as f64).clamp(1.5, 10.0) * 0.45;

    let up_rgb = rgb_of(GREEN);
    let dn_rgb = rgb_of(RED);
    for i in 0..n {
        let frac = (bars.time[i] as f64 - base_t) / dt_total;
        let x = dst_x0 + frac * span_x;
        let dp_o = bars.open[i] - base_c;
        let dp_h = bars.high[i] - base_c;
        let dp_l = bars.low[i] - base_c;
        let dp_c = bars.close[i] - base_c;
        let yo = c.v.to_screen(Anchor { time: dst_t0, price: dst_price0 + dp_o })[1];
        let yh = c.v.to_screen(Anchor { time: dst_t0, price: dst_price0 + dp_h })[1];
        let yl = c.v.to_screen(Anchor { time: dst_t0, price: dst_price0 + dp_l })[1];
        let yc = c.v.to_screen(Anchor { time: dst_t0, price: dst_price0 + dp_c })[1];
        let rgb = if bars.close[i] >= bars.open[i] { up_rgb } else { dn_rgb };
        stroke_line(out, [x, yh], [x, yl], rgb, 1.0, 0.55);
        out.push(Prim::Fill {
            pts: rect_pts([x - step_w, yo], [x + step_w, yc]),
            alpha: 0.45,
            rgb: Some(rgb),
        });
    }
    c.label(out, [dst_x0 + span_x * 0.5, top_y - 10.0], format!("Pattern ({n} bars)"), Align::Center, None);
}

/// Freehand stroke rendered as projected synthetic OHLC ghost candles.
fn ghost_feed(_c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    out.push(Prim::Stroke {
        pts: p.to_vec(),
        width: Some(1.0),
        alpha: 0.4,
        rgb: None,
    });
    let up_rgb = rgb_of(GREEN);
    let dn_rgb = rgb_of(RED);
    let mut prev = p[0];
    let step = (p.len() / 24).max(1);
    for (i, &cur) in p.iter().enumerate().skip(step).step_by(step) {
        let up = cur[1] <= prev[1];
        let rgb = if up { up_rgb } else { dn_rgb };
        let body_h = (cur[1] - prev[1]).abs().max(2.0);
        let wick = body_h * 0.35 + 3.0;
        let x = (prev[0] + cur[0]) * 0.5;
        let y_top = prev[1].min(cur[1]);
        let y_bot = prev[1].max(cur[1]);
        let half_w = ((cur[0] - prev[0]).abs() * 0.35).clamp(2.0, 6.0);
        // Deterministic pseudo-variation so wicks look candle-like without randomness.
        let bias = if i % 2 == 0 { 1.0 } else { 0.6 };
        stroke_line(out, [x, y_top - wick * bias], [x, y_bot + wick * (1.3 - bias)], rgb, 1.0, 0.7);
        out.push(Prim::Fill {
            pts: rect_pts([x - half_w, y_top], [x + half_w, y_bot]),
            alpha: 0.55,
            rgb: Some(rgb),
        });
        prev = cur;
    }
}

/// Auto-mitigating supply or demand zone: extends right until a bar breaches the far edge.
fn zone(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>, supply: bool) {
    if p.len() < 2 {
        return;
    }
    let (a0, a1) = (c.d.points[0], c.d.points[1]);
    let t_start = a0.time.min(a1.time);
    let p_lo = a0.price.min(a1.price);
    let p_hi = a0.price.max(a1.price);
    let x0 = p[0][0].min(p[1][0]);
    let y_top = p[0][1].min(p[1][1]);
    let y_bot = p[0][1].max(p[1][1]);
    let size = c.v.size();

    let mut x1 = size[0];
    let mut mitigated = false;
    if let Some(bars) = c.v.bars_in(t_start, f64::INFINITY) {
        let t_check = a0.time.max(a1.time);
        for i in 0..bars.len() {
            let bt = bars.time[i] as f64;
            if bt <= t_check {
                continue;
            }
            let breached = if supply {
                bars.high[i] >= p_hi
            } else {
                bars.low[i] <= p_lo
            };
            if breached {
                x1 = c.v.to_screen(Anchor { time: bt, price: if supply { p_hi } else { p_lo } })[0];
                mitigated = true;
                break;
            }
        }
    }
    let x1 = x1.max(x0 + 8.0);
    let hex = if supply { RED } else { GREEN };
    let alpha = if mitigated { 0.08 } else { 0.16 };
    fill_rgb(out, rect_pts([x0, y_top], [x1, y_bot]), alpha, hex);
    let rgb = rgb_of(hex);
    let w = if mitigated { 1.0 } else { 1.5 };
    stroke_line(out, [x0, y_top], [x1, y_top], rgb, w, 0.9);
    stroke_line(out, [x0, y_bot], [x1, y_bot], rgb, w, 0.9);
    stroke_line(out, [x0, y_top], [x0, y_bot], rgb, w, 0.9);
    if mitigated {
        stroke_line(out, [x1, y_top], [x1, y_bot], rgb, w, 0.6);
    }
    let tag = match (supply, mitigated) {
        (true, false) => "Supply · Fresh",
        (true, true) => "Supply · Mitigated",
        (false, false) => "Demand · Fresh",
        (false, true) => "Demand · Mitigated",
    };
    let label = if c.d.text.trim().is_empty() {
        tag.to_string()
    } else {
        format!("{} ({tag})", c.d.text.trim())
    };
    c.label(out, [x0 + 6.0, (y_top + y_bot) * 0.5], label, Align::Left, None);
}

/// Local-first idea/bookmark card (no social backend required).
fn idea_bookmark(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    let pt = p[0];
    let text = c.d.text.trim();
    let lines: Vec<&str> = if text.is_empty() {
        vec!["Idea bookmark", "Double-click to add note or URL"]
    } else {
        text.lines().collect()
    };
    let r = c.text_box(out, [pt[0] + 10.0, pt[1] - 12.0], &lines, Some(0.18));
    // Diamond marker at anchor.
    let d = 5.0;
    c.fill(
        out,
        vec![[pt[0], pt[1] - d], [pt[0] + d, pt[1]], [pt[0], pt[1] + d], [pt[0] - d, pt[1]]],
        0.9,
    );
    // Border around card.
    for seg in [
        ([r[0], r[1]], [r[2], r[1]]),
        ([r[2], r[1]], [r[2], r[3]]),
        ([r[2], r[3]], [r[0], r[3]]),
        ([r[0], r[3]], [r[0], r[1]]),
    ] {
        c.line(out, seg.0, seg.1);
    }
}

/// Single-leg options strategy marker with strike price and stylized payoff curve.
#[allow(clippy::too_many_arguments)]
fn option_marker(
    c: &Ctx<'_>,
    p: &[[f64; 2]],
    out: &mut Vec<Prim>,
    code: &str,
    name: &str,
    hex: &str,
    is_long: bool,
    is_call: bool,
) {
    let pt = p[0];
    let strike = c.d.points[0].price;
    let rgb = rgb_of(hex);
    let y_base = pt[1];
    // Horizontal zero-line of mini payoff diagram.
    let x0 = pt[0] - 18.0;
    let x_k = pt[0];
    let x1 = pt[0] + 18.0;
    let dy = 12.0;
    stroke_line(out, [x0, y_base], [x1, y_base], rgb, 1.0, 0.45);
    // Mini payoff curve.
    let pts = match (is_long, is_call) {
        (true, true) => vec![[x0, y_base + 3.0], [x_k, y_base + 3.0], [x1, y_base - dy]],
        (false, true) => vec![[x0, y_base - 3.0], [x_k, y_base - 3.0], [x1, y_base + dy]],
        (true, false) => vec![[x0, y_base - dy], [x_k, y_base + 3.0], [x1, y_base + 3.0]],
        (false, false) => vec![[x0, y_base + dy], [x_k, y_base - 3.0], [x1, y_base - 3.0]],
    };
    out.push(Prim::Stroke {
        pts,
        width: Some(2.0),
        alpha: 1.0,
        rgb: Some(rgb),
    });
    let title = if c.d.text.trim().is_empty() {
        format!("{code} · {name} @ {}", c.v.price_text(strike))
    } else {
        format!("{code} @ {} · {}", c.v.price_text(strike), c.d.text.trim())
    };
    out.push(Prim::Label {
        p: [x1 + 6.0, y_base],
        text: title,
        align: Align::Left,
        ink: Ink::OnBox,
        bg: Some(Ink::Css(hex.to_string())),
        font: Font::BOLD,
    });
}

/// ATM straddle overlay: horizontal strike line + V-shaped mini payoff curve.
fn straddle(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    let pt = p[0];
    let strike = c.d.points[0].price;
    let rgb = rgb_of(GREEN);
    let size = c.v.size();
    stroke_line(out, [pt[0], pt[1]], [size[0], pt[1]], rgb, 1.0, 0.45);
    let pts = vec![[pt[0] - 16.0, pt[1] - 14.0], [pt[0], pt[1] + 6.0], [pt[0] + 16.0, pt[1] - 14.0]];
    out.push(Prim::Stroke { pts, width: Some(2.0), alpha: 1.0, rgb: Some(rgb) });
    let label = if c.d.text.trim().is_empty() {
        format!("Straddle @ {}", c.v.price_text(strike))
    } else {
        format!("Straddle @ {} · {}", c.v.price_text(strike), c.d.text.trim())
    };
    out.push(Prim::Label {
        p: [pt[0] + 22.0, pt[1]],
        text: label,
        align: Align::Left,
        ink: Ink::OnBox,
        bg: Some(Ink::Css(GREEN.to_string())),
        font: Font::BOLD,
    });
}

/// Strangle overlay: shaded corridor between two strikes extending to the right edge.
fn strangle(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    let size = c.v.size();
    let x0 = p[0][0].min(p[1][0]);
    let x1 = size[0].max(x0 + 40.0);
    let y_top = p[0][1].min(p[1][1]);
    let y_bot = p[0][1].max(p[1][1]);
    fill_rgb(out, rect_pts([x0, y_top], [x1, y_bot]), 0.12, GREEN);
    let rgb = rgb_of(GREEN);
    stroke_line(out, [x0, y_top], [x1, y_top], rgb, 1.5, 0.9);
    stroke_line(out, [x0, y_bot], [x1, y_bot], rgb, 1.5, 0.9);
    let (p_lo, p_hi) = (c.d.points[0].price.min(c.d.points[1].price), c.d.points[0].price.max(c.d.points[1].price));
    c.label(out, [x0 + 6.0, (y_top + y_bot) * 0.5], format!("Strangle {}/{}", c.v.price_text(p_lo), c.v.price_text(p_hi)), Align::Left, None);
}

/// Iron condor overlay: inner short corridor (green) + symmetric protective outer wings (red).
fn iron_condor(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    let size = c.v.size();
    let x0 = p[0][0].min(p[1][0]);
    let x1 = size[0].max(x0 + 40.0);
    let y_top = p[0][1].min(p[1][1]);
    let y_bot = p[0][1].max(p[1][1]);
    let wing = ((y_bot - y_top) * 0.35).max(10.0);
    fill_rgb(out, rect_pts([x0, y_top], [x1, y_bot]), 0.12, GREEN);
    fill_rgb(out, rect_pts([x0, y_top - wing], [x1, y_top]), 0.10, RED);
    fill_rgb(out, rect_pts([x0, y_bot], [x1, y_bot + wing]), 0.10, RED);
    let (g, r) = (rgb_of(GREEN), rgb_of(RED));
    stroke_line(out, [x0, y_top], [x1, y_top], g, 1.5, 0.9);
    stroke_line(out, [x0, y_bot], [x1, y_bot], g, 1.5, 0.9);
    stroke_line(out, [x0, y_top - wing], [x1, y_top - wing], r, 1.0, 0.8);
    stroke_line(out, [x0, y_bot + wing], [x1, y_bot + wing], r, 1.0, 0.8);
    let (p_lo, p_hi) = (c.d.points[0].price.min(c.d.points[1].price), c.d.points[0].price.max(c.d.points[1].price));
    c.label(out, [x0 + 6.0, (y_top + y_bot) * 0.5], format!("Iron Condor {}/{}", c.v.price_text(p_lo), c.v.price_text(p_hi)), Align::Left, None);
}

/// Vertical spread overlay: capped risk/reward corridor between two strikes.
fn vertical_spread(c: &Ctx<'_>, p: &[[f64; 2]], out: &mut Vec<Prim>) {
    if p.len() < 2 {
        return;
    }
    let size = c.v.size();
    let x0 = p[0][0].min(p[1][0]);
    let x1 = size[0].max(x0 + 40.0);
    let y_top = p[0][1].min(p[1][1]);
    let y_bot = p[0][1].max(p[1][1]);
    let bullish = c.d.points[1].price >= c.d.points[0].price;
    let hex = if bullish { GREEN } else { RED };
    fill_rgb(out, rect_pts([x0, y_top], [x1, y_bot]), 0.14, hex);
    let rgb = rgb_of(hex);
    stroke_line(out, [x0, y_top], [x1, y_top], rgb, 1.5, 0.9);
    stroke_line(out, [x0, y_bot], [x1, y_bot], rgb, 1.5, 0.9);
    let (p_lo, p_hi) = (c.d.points[0].price.min(c.d.points[1].price), c.d.points[0].price.max(c.d.points[1].price));
    let dir = if bullish { "Bull Spread" } else { "Bear Spread" };
    c.label(out, [x0 + 6.0, (y_top + y_bot) * 0.5], format!("{dir} {}/{} (width {})", c.v.price_text(p_lo), c.v.price_text(p_hi), c.v.price_text(p_hi - p_lo)), Align::Left, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{BarSlice, View, prims as emit};
    use crate::model::{Drawing, Params};

    struct TestView {
        times: Vec<i64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        vol: Vec<f64>,
    }

    impl View for TestView {
        fn size(&self) -> [f64; 2] {
            [800.0, 400.0]
        }
        fn to_screen(&self, a: Anchor) -> [f64; 2] {
            [a.time * 10.0, 400.0 - a.price]
        }
        fn screen_anchor(&self, p: [f64; 2]) -> Anchor {
            Anchor { time: p[0] / 10.0, price: 400.0 - p[1] }
        }
        fn index_of(&self, t: f64) -> f64 {
            t
        }
        fn chart_of(&self, a: Anchor) -> [f64; 2] {
            [a.time, a.price]
        }
        fn chart_at(&self, p: [f64; 2]) -> [f64; 2] {
            [p[0] / 10.0, 400.0 - p[1]]
        }
        fn price_text(&self, price: f64) -> String {
            format!("{price:.2}")
        }
        fn bars_in(&self, t0: f64, t1: f64) -> Option<BarSlice<'_>> {
            let lo = self.times.partition_point(|&t| (t as f64) < t0);
            let hi = self.times.partition_point(|&t| (t as f64) <= t1);
            Some(BarSlice {
                time: &self.times[lo..hi],
                open: &self.open[lo..hi],
                high: &self.high[lo..hi],
                low: &self.low[lo..hi],
                close: &self.close[lo..hi],
                volume: &self.vol[lo..hi],
            })
        }
    }

    fn test_view() -> TestView {
        let times = (0..20).collect();
        let open = (0..20).map(|i| 100.0 + i as f64).collect();
        let high = (0..20).map(|i| 105.0 + i as f64).collect();
        let low = (0..20).map(|i| 98.0 + i as f64).collect();
        let close = (0..20).map(|i| 102.0 + i as f64).collect();
        let vol = vec![1000.0; 20];
        TestView { times, open, high, low, close, vol }
    }

    fn mk(kind: Kind, points: Vec<Anchor>) -> Drawing {
        Drawing {
            id: 1,
            kind,
            points,
            color: "#2962ff".into(),
            width: 1.5,
            dashed: false,
            text: String::new(),
            layer: 0,
            params: Params::default(),
        }
    }

    #[test]
    fn extras_emit_and_round_trip() {
        let v = test_view();
        let cases = [
            mk(Kind::Sector, vec![Anchor { time: 2.0, price: 100.0 }, Anchor { time: 8.0, price: 120.0 }, Anchor { time: 8.0, price: 90.0 }]),
            mk(Kind::BarsPattern, vec![Anchor { time: 2.0, price: 100.0 }, Anchor { time: 8.0, price: 120.0 }]),
            mk(Kind::GhostFeed, vec![Anchor { time: 2.0, price: 100.0 }, Anchor { time: 4.0, price: 110.0 }, Anchor { time: 6.0, price: 105.0 }]),
            mk(Kind::SupplyZone, vec![Anchor { time: 1.0, price: 110.0 }, Anchor { time: 3.0, price: 115.0 }]),
            mk(Kind::DemandZone, vec![Anchor { time: 1.0, price: 105.0 }, Anchor { time: 3.0, price: 100.0 }]),
            mk(Kind::IdeaBookmark, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::LongCall, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::ShortPut, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::LongPut, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::ShortCall, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::Straddle, vec![Anchor { time: 5.0, price: 110.0 }]),
            mk(Kind::Strangle, vec![Anchor { time: 2.0, price: 105.0 }, Anchor { time: 6.0, price: 115.0 }]),
            mk(Kind::IronCondor, vec![Anchor { time: 2.0, price: 105.0 }, Anchor { time: 6.0, price: 115.0 }]),
            mk(Kind::VerticalSpread, vec![Anchor { time: 2.0, price: 105.0 }, Anchor { time: 6.0, price: 115.0 }]),
        ];
        for d in cases {
            let mut out = Vec::new();
            emit(&d, &v, &mut out);
            assert!(!out.is_empty(), "{:?} emitted nothing", d.kind);
            let json = serde_json::to_string(&d).unwrap();
            let back: Drawing = serde_json::from_str(&json).unwrap();
            assert_eq!(back.kind, d.kind);
        }
    }

    #[test]
    fn supply_zone_marks_mitigated_when_breached() {
        let v = test_view();
        // High reaches 115 at bar 10 (105 + 10 = 115).
        let d = mk(Kind::SupplyZone, vec![Anchor { time: 1.0, price: 110.0 }, Anchor { time: 3.0, price: 115.0 }]);
        let mut out = Vec::new();
        emit(&d, &v, &mut out);
        let has_mitigated = out.iter().any(|p| matches!(p, Prim::Label { text, .. } if text.contains("Mitigated")));
        assert!(has_mitigated, "expected Supply zone to be marked Mitigated");
    }
}
