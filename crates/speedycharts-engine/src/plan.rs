//! An option plan on the price chart: its P&L by price and date to the right of the last
//! candle, breakevens and the expected-move cone (docs/ARCHITECTURE.md section 17.2).

use crate::{Align, Label};
use serde::Deserialize;
use speedycharts_draw::TimeAxis;
use speedycharts_model::{PriceScale, TimeScale, format};
use speedycharts_render::Rect;

/// What to draw, computed by `speedycharts-options`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanOverlay {
    pub name: String,
    /// Column edges, UTC seconds, ascending.
    pub times: Vec<f64>,
    /// Row edges, prices, descending.
    pub prices: Vec<f64>,
    /// P&L per row and column.
    pub pnl: Vec<Vec<f64>>,
    pub breakevens: Vec<f64>,
    /// The price the cone starts from.
    pub forward: f64,
    /// Annual volatility of the cone, as a fraction (0: no cone).
    pub sigma: f64,
}

impl PlanOverlay {
    pub fn parse(json: &str) -> Result<PlanOverlay, String> {
        let p: PlanOverlay = serde_json::from_str(json).map_err(|e| format!("plan: {e}"))?;
        let cells = p.times.len().saturating_sub(1);
        let rows = p.prices.len().saturating_sub(1);
        if cells == 0
            || rows == 0
            || cells * rows > 40_000
            || p.pnl.len() != rows
            || p.pnl.iter().any(|r| r.len() != cells)
            || p.times.windows(2).any(|w| w[1] <= w[0])
            || p.prices.windows(2).any(|w| w[1] >= w[0])
        {
            return Err("plan: the grid does not match its edges".into());
        }
        Ok(p)
    }
}

/// The pane and scales the plan is drawn on.
pub(crate) struct PlanFrame<'a> {
    pub bars: &'a [i64],
    pub axis: &'a TimeAxis,
    pub time: TimeScale,
    pub price: PriceScale,
    pub top: f64,
    pub height: f64,
    pub width: f64,
    pub dpr: f64,
    pub decimals: usize,
    pub up: [f32; 4],
    pub down: [f32; 4],
    pub text: &'static str,
}

pub(crate) fn draw(p: &PlanOverlay, f: &PlanFrame, back: &mut Vec<Rect>, labels: &mut Vec<Label>) {
    let x = |t: f64| f.time.x_of(f.axis.index_of(f.bars, t));
    let px = |v: f64| (v * f.dpr).round() as f32;
    let rect = |x0: f64, x1: f64, y0: f64, y1: f64, color: [f32; 4]| {
        let (x0, x1) = (x0.max(0.0), x1.min(f.width));
        let (y0, y1) = (y0.max(f.top), y1.min(f.top + f.height));
        (x1 > x0 && y1 > y0).then(|| Rect {
            x: px(x0),
            y: px(y0),
            w: (px(x1) - px(x0)).max(1.0),
            h: (px(y1) - px(y0)).max(1.0),
            color,
        })
    };
    let xs: Vec<f64> = p.times.iter().map(|&t| x(t)).collect();
    let (left, right) = (xs[0], xs[xs.len() - 1]);
    if right <= 0.0 || left >= f.width {
        return;
    }
    let ys: Vec<f64> = p.prices.iter().map(|&v| f.price.y_of(v)).collect();
    let max = p
        .pnl
        .iter()
        .flatten()
        .filter(|v| v.is_finite())
        .fold(1e-9f64, |m, v| m.max(v.abs()));
    for (row, y) in p.pnl.iter().zip(ys.windows(2)) {
        for (v, w) in row.iter().zip(xs.windows(2)) {
            let c = if *v >= 0.0 { f.up } else { f.down };
            // The square root keeps small profits and losses visible.
            let alpha = 0.04 + 0.32 * (v.abs() / max).min(1.0).sqrt() as f32;
            back.extend(rect(w[0], w[1], y[0], y[1], [c[0], c[1], c[2], alpha]));
        }
    }
    for &b in &p.breakevens {
        let y = f.price.y_of(b);
        if y > f.top + 6.0 && y < f.top + f.height - 6.0 {
            back.extend(rect(left, right, y - 0.5, y + 0.5, [0.96, 0.65, 0.14, 0.9]));
            labels.push(label(
                left.max(0.0) + 4.0,
                y - 8.0,
                format!("Breakeven {}", format::price(b, f.decimals)),
                "#f5a623",
            ));
        }
    }
    // One and two standard deviations, stepped every few pixels.
    if p.sigma > 0.0 && right > left {
        let span = (p.times[p.times.len() - 1] - p.times[0]) / 86_400.0;
        let steps = ((right - left) / 3.0).clamp(1.0, 400.0) as usize;
        for i in 0..steps {
            let (a, b) = (i as f64 / steps as f64, (i + 1) as f64 / steps as f64);
            let years = span * (a + b) * 0.5 / 365.0;
            let m = p.sigma * years.sqrt();
            for (k, alpha) in [(1.0, 0.85), (2.0, 0.45)] {
                for side in [-1.0, 1.0] {
                    let y = f.price.y_of(p.forward * (side * k * m).exp());
                    back.extend(rect(
                        left + (right - left) * a,
                        left + (right - left) * b,
                        y - 0.6,
                        y + 0.6,
                        [0.55, 0.6, 0.7, alpha],
                    ));
                }
            }
        }
    }
    // At the bottom: the top belongs to the captions of the chart and its profiles.
    let bottom = ys[ys.len() - 1].min(f.top + f.height) - 10.0;
    labels.push(label(
        left.max(0.0) + 4.0,
        bottom.max(f.top + 8.0),
        format!("{} · model P&L, 1σ and 2σ moves", p.name),
        f.text,
    ));
}

fn label(x: f64, y: f64, text: String, color: &'static str) -> Label {
    Label {
        x: x as f32,
        y: y as f32,
        text,
        align: Align::Left,
        color: color.into(),
        background: None,
        bold: false,
        font: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::ScaleMode;

    const JSON: &str = r#"{"name":"Fly","times":[864000,950400,1036800],"prices":[110,100,90],
        "pnl":[[1,2],[-3,4]],"breakevens":[95],"forward":100,"sigma":0.2}"#;

    #[test]
    fn draws_after_the_last_bar_inside_the_pane() {
        let bars: Vec<i64> = (0..11).map(|d| d * 86_400).collect();
        let axis = TimeAxis::infer(&bars, 0);
        let f = PlanFrame {
            bars: &bars,
            axis: &axis,
            time: TimeScale {
                spacing: 50.0,
                right: 14.0,
                width: 700.0,
            },
            price: PriceScale::fit_mode(85.0, 115.0, 0.0, 400.0, 0.0, ScaleMode::Linear, 0.0),
            top: 0.0,
            height: 400.0,
            width: 700.0,
            dpr: 1.0,
            decimals: 2,
            up: [0.0, 1.0, 0.0, 1.0],
            down: [1.0, 0.0, 0.0, 1.0],
            text: "#888888",
        };
        let (mut rects, mut labels) = (Vec::new(), Vec::new());
        draw(
            &PlanOverlay::parse(JSON).unwrap(),
            &f,
            &mut rects,
            &mut labels,
        );
        // The last bar is index 10, at x = 500.
        assert!(
            rects
                .iter()
                .all(|r| r.x >= 499.0 && r.x + r.w <= 701.0 && r.y >= 0.0)
        );
        assert_eq!(rects[..4].iter().filter(|r| r.color[0] == 1.0).count(), 1);
        assert!(labels.iter().any(|l| l.text == "Breakeven 95.00"));
    }

    #[test]
    fn a_grid_that_does_not_fit_is_refused() {
        assert!(PlanOverlay::parse(&JSON.replace("[-3,4]", "[-3]")).is_err());
        assert!(PlanOverlay::parse(&JSON.replace("[110,100,90]", "[90,100,110]")).is_err());
    }
}
