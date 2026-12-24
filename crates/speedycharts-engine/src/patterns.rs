//! Candlestick patterns named on the chart: a mark and a name under bullish ones and above
//! bearish ones, with the candles they are made of shaded.

use crate::{Align, Label};
use serde::Deserialize;
use speedycharts_model::{Bars, PriceScale, TimeScale};
use speedycharts_render::Rect;
use speedycharts_ta::patterns::{Hit, Kind, scan};

/// Below this many pixels a bar there is no telling candles apart.
const MIN_SPACING: f64 = 1.0;
/// Below this only patterns of three candles and more are shown: every one would be a blur.
const ALL_SPACING: f64 = 5.0;
const ROW: f64 = 14.0;
const AMBER: ([f32; 4], &str) = ([1.0, 0.6, 0.0, 1.0], "#ff9800");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Which {
    #[default]
    All,
    Bullish,
    Bearish,
}

/// What to name, from the host as JSON.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PatternConfig {
    pub on: bool,
    pub which: Which,
    /// Also the shapes that every few candles have (long lines, spinning tops).
    pub everyday: bool,
}

/// Patterns found so far, in the bars from `start` to `end`.
#[derive(Default)]
pub(crate) struct Patterns {
    pub config: PatternConfig,
    start: usize,
    end: usize,
    hits: Vec<Hit>,
}

/// What the drawing needs to know of a frame.
pub(crate) struct PatternFrame<'a> {
    pub bars: &'a Bars,
    pub time: TimeScale,
    pub from: usize,
    pub to: usize,
    pub price: PriceScale,
    pub top: f64,
    pub height: f64,
    pub width: f64,
    pub dpr: f64,
    /// The bar under the crosshair.
    pub hover: Option<usize>,
    pub up: ([f32; 4], &'static str),
    pub down: ([f32; 4], &'static str),
    pub text: &'static str,
}

impl Patterns {
    /// Bars changed from index `from` on.
    pub fn changed(&mut self, from: usize) {
        if from < self.end {
            self.end = from.max(self.start);
            let end = self.end;
            self.hits.retain(|h| h.index < end);
        }
    }

    /// Look through the bars from `from` to `to`, unless that is done.
    fn find(&mut self, bars: &Bars, from: usize, to: usize) {
        if from < self.start || from > self.end {
            // A little more on both sides, so that panning finds it done.
            let margin = to - from;
            self.start = from.saturating_sub(margin);
            self.end = (to + margin).min(bars.len());
            self.hits = scan(bars, self.start, self.end);
        } else if to > self.end {
            self.hits.extend(scan(bars, self.end, to));
            self.end = to;
        }
    }

    fn wants(&self, h: &Hit) -> bool {
        let k = h.kind();
        (self.config.everyday || !k.everyday)
            && match self.config.which {
                Which::All => true,
                Which::Bullish => h.value > 0 && !k.neutral,
                Which::Bearish => h.value < 0 && !k.neutral,
            }
    }

    /// The names of the patterns that end at a bar.
    pub fn at(&self, bars: &Bars, index: usize) -> Vec<String> {
        if !self.config.on || index >= bars.len() {
            return Vec::new();
        }
        scan(bars, index, index + 1)
            .iter()
            .filter(|h| self.wants(h))
            .map(|h| {
                let way = match h.value {
                    _ if h.kind().neutral => "",
                    200.. => " (bullish, confirmed)",
                    ..=-200 => " (bearish, confirmed)",
                    1.. => " (bullish)",
                    _ => " (bearish)",
                };
                format!("{}{way}", h.kind().name)
            })
            .collect()
    }

    pub fn draw(
        &mut self,
        f: &PatternFrame,
        back: &mut Vec<Rect>,
        front: &mut Vec<Rect>,
        labels: &mut Vec<Label>,
    ) {
        if !self.config.on || f.to <= f.from {
            return;
        }
        let mut note = |text: String| {
            labels.push(Label {
                x: 10.0,
                y: (f.top + f.height - 36.0) as f32,
                text,
                align: Align::Left,
                color: f.text.into(),
                background: None,
                bold: false,
                font: 0,
            });
        };
        if f.time.spacing < MIN_SPACING {
            return note("Patterns: zoom in to see them".into());
        }
        self.find(f.bars, f.from, f.to);
        let least = if f.time.spacing < ALL_SPACING { 3 } else { 1 };
        let here = f.hover.map_or(Vec::new(), |i| self.at(f.bars, i));
        if !here.is_empty() {
            note(format!("Patterns: {}", here.join(", ")));
        } else if least > 1 {
            note("Patterns: the larger ones; zoom in for all".into());
        }
        let px = |v: f64| (v * f.dpr).round() as f32;
        // Where names already stand: left, right, y.
        let mut taken: Vec<(f64, f64, f64)> = Vec::new();
        let first = self.hits.partition_point(|h| h.index < f.from);
        let mut shown = usize::MAX;
        // Names to place: the pattern, x, y of its mark, direction and colour.
        let mut names: Vec<(&'static Kind, f64, f64, f64, &'static str)> = Vec::new();
        for h in self.hits[first..].iter().take_while(|h| h.index < f.to) {
            // One name a candle, the most telling; the crosshair lists the others.
            if h.index == shown || h.kind().candles < least || !self.wants(h) {
                continue;
            }
            shown = h.index;
            let k = h.kind();
            let bull = h.value > 0;
            let (color, css) = match (k.neutral, bull) {
                (true, _) => AMBER,
                (_, true) => f.up,
                _ => f.down,
            };
            let a = (h.index + 1).saturating_sub(k.candles);
            let candles = a..=h.index;
            let hi = f.price.y_of(
                f.bars.high[candles.clone()]
                    .iter()
                    .copied()
                    .fold(f64::MIN, f64::max),
            );
            let lo = f
                .price
                .y_of(f.bars.low[candles].iter().copied().fold(f64::MAX, f64::min));
            let x = f.time.x_of(h.index as f64);
            let half = f.time.spacing * 0.5;
            let (bottom, right) = (f.top + f.height, f.width);
            if x < 0.0 || x > right {
                continue;
            }
            if k.candles > 1 {
                let x0 = (f.time.x_of(a as f64) - half).max(0.0);
                let x1 = (x + half).min(right);
                let (y0, y1) = ((hi - 3.0).max(f.top), (lo + 3.0).min(bottom));
                if x1 > x0 && y1 > y0 {
                    back.push(Rect {
                        x: px(x0),
                        y: px(y0),
                        w: px(x1) - px(x0),
                        h: px(y1) - px(y0),
                        color: [color[0], color[1], color[2], 0.13],
                    });
                }
            }
            let way = if bull { 1.0 } else { -1.0 };
            let y = if bull { lo } else { hi } + way * 8.0;
            if y < f.top + 2.0 || y > bottom - 2.0 {
                continue;
            }
            let s = half.clamp(2.0, 3.0);
            front.push(Rect {
                x: px(x - s),
                y: px(y - s),
                w: px(2.0 * s),
                h: px(2.0 * s),
                color,
            });
            names.push((k, x, y, way, css));
        }
        // The most telling first, so that they find room.
        names.sort_by_key(|(k, ..)| (k.everyday, std::cmp::Reverse(k.candles)));
        let right = f.width;
        let bottom = f.top + f.height;
        for (k, x, y, way, css) in names {
            let w = k.name.chars().count() as f64 * 3.3 + 4.0;
            // Clear of the candles beside it too, unless that is far off.
            let at = |px: f64| f.time.index_at(px).round().clamp(0.0, (f.to - 1) as f64) as usize;
            let beside = at(x - w * 0.8)..=at(x + w * 0.8);
            let clear = if way > 0.0 {
                let lows = f.bars.low[beside].iter().copied().fold(f64::MAX, f64::min);
                (f.price.y_of(lows) + 2.0).clamp(y, y + 40.0)
            } else {
                let highs = f.bars.high[beside].iter().copied().fold(f64::MIN, f64::max);
                (f.price.y_of(highs) - 2.0).clamp(y - 40.0, y)
            };
            let free = (0..4)
                .map(|row| clear + way * (12.0 + ROW * f64::from(row)))
                .find(|&y| {
                    y > f.top + if x < 420.0 { 46.0 } else { 8.0 }
                        && y < bottom - 8.0
                        && !taken
                            .iter()
                            .any(|&(l, r, ty)| l < x + w && r > x - w && (ty - y).abs() < ROW)
                });
            if let Some(y) = free
                && x > w * 0.5
                && x < right - w * 0.5
            {
                taken.push((x - w, x + w, y));
                labels.push(Label {
                    x: x as f32,
                    y: y as f32,
                    text: k.name.into(),
                    align: Align::Center,
                    color: css.into(),
                    background: None,
                    bold: false,
                    // 11 px.
                    font: 44,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::{ScaleMode, synthetic};

    fn frame(bars: &Bars, from: usize, to: usize, spacing: f64) -> PatternFrame<'_> {
        let (lo, hi) = (from..to).fold((f64::MAX, f64::MIN), |(a, b), i| {
            (a.min(bars.low[i]), b.max(bars.high[i]))
        });
        PatternFrame {
            bars,
            time: TimeScale {
                spacing,
                right: to as f64,
                width: (to - from) as f64 * spacing,
            },
            from,
            to,
            price: PriceScale::fit_mode(lo, hi, 40.0, 460.0, 0.05, ScaleMode::Linear, 0.0),
            top: 0.0,
            height: 500.0,
            width: (to - from) as f64 * spacing,
            dpr: 1.0,
            hover: None,
            up: ([0.0, 1.0, 0.0, 1.0], "#00ff00"),
            down: ([1.0, 0.0, 0.0, 1.0], "#ff0000"),
            text: "#888888",
        }
    }

    fn draw(p: &mut Patterns, f: &PatternFrame) -> (usize, Vec<Label>) {
        let (mut back, mut front, mut labels) = (Vec::new(), Vec::new(), Vec::new());
        p.draw(f, &mut back, &mut front, &mut labels);
        (front.len(), labels)
    }

    #[test]
    fn names_what_it_finds_without_overlap() {
        let bars = synthetic::daily(600, 100.0, 3);
        let mut p = Patterns {
            config: PatternConfig {
                on: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let (marks, labels) = draw(&mut p, &frame(&bars, 400, 500, 12.0));
        assert!(marks > 10 && labels.len() > 5 && labels.len() <= marks);
        for (i, a) in labels.iter().enumerate() {
            for b in &labels[i + 1..] {
                let close = (a.y - b.y).abs() < 13.0;
                let room = (a.text.len() + b.text.len()) as f32 * 3.3;
                assert!(!close || (a.x - b.x).abs() >= room, "{a:?} {b:?}");
            }
        }
        // Only one side.
        p.config.which = Which::Bullish;
        let (_, only) = draw(&mut p, &frame(&bars, 400, 500, 12.0));
        assert!(!only.is_empty() && only.iter().all(|l| l.color == "#00ff00"));
        // Zoomed out: the larger ones only; then too small to tell candles apart; and off.
        p.config.which = Which::All;
        let every = draw(&mut p, &frame(&bars, 0, 600, 6.0)).0;
        let larger = draw(&mut p, &frame(&bars, 0, 600, 2.0)).0;
        assert!(larger > 0 && larger < every / 2, "{larger} {every}");
        let (marks, labels) = draw(&mut p, &frame(&bars, 0, 600, 0.5));
        assert_eq!((marks, labels.len()), (0, 1));
        p.config.on = false;
        assert_eq!(draw(&mut p, &frame(&bars, 400, 500, 12.0)).1.len(), 0);
    }

    #[test]
    fn what_is_kept_equals_a_fresh_search() {
        let all = synthetic::daily(900, 100.0, 8);
        let mut p = Patterns::default();
        let mut bars = all.clone();
        bars.truncate(700);
        p.find(&bars, 600, 700);
        for n in 700..900 {
            // A forming bar, then its final values and the next one.
            let last = n - 1;
            bars = all.clone();
            bars.truncate(n);
            bars.close[last] = bars.open[last];
            p.changed(last);
            p.find(&bars, n - 100, n);
            bars.close[last] = all.close[last];
            p.changed(last);
            p.find(&bars, n - 100, n);
        }
        assert_eq!(p.hits, scan(&bars, p.start, p.end));
        p.find(&bars, 5, 50);
        assert_eq!(p.hits, scan(&bars, p.start, p.end));
    }
}
