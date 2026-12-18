//! The camera: bar index ↔ x and price ↔ y, plus axis tick generation.
//! All positions are CSS pixels inside the plot area.

use crate::time::{Date, days_from_civil};

/// Horizontal camera. Bar `i` is centred at `x_of(i)`; the x axis is the bar index
/// (docs/ARCHITECTURE.md 5.2), so gaps such as weekends take no space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeScale {
    /// Bar index (fractional) at the right edge of the plot.
    pub right: f64,
    /// Pixels per bar.
    pub spacing: f64,
    /// Plot width in pixels.
    pub width: f64,
}

/// Absolute floor for pixels per bar; in practice zoom-out stops when the whole
/// series fits (see [`TimeScale::min_spacing`]).
pub const MIN_SPACING: f64 = 1e-5;
pub const MAX_SPACING: f64 = 60.0;

impl TimeScale {
    /// Show the last `bars` bars of a series of length `n`, with a small right margin.
    pub fn fit_last(n: usize, bars: f64, width: f64) -> Self {
        let width = width.max(1.0);
        let bars = bars.clamp(1.0, (n.max(1)) as f64 + 3.0);
        let spacing = (width / bars).clamp(MIN_SPACING, MAX_SPACING);
        Self {
            right: n as f64 - 1.0 + 3.0,
            spacing,
            width,
        }
    }

    pub fn x_of(&self, index: f64) -> f64 {
        self.width + (index - self.right) * self.spacing
    }

    pub fn index_at(&self, x: f64) -> f64 {
        self.right + (x - self.width) / self.spacing
    }

    /// Index range `[from, to)` of bars at least partly visible, clamped to `0..n`.
    pub fn visible(&self, n: usize) -> (usize, usize) {
        let from = self.index_at(0.0).floor().max(0.0) as usize;
        let to = (self.index_at(self.width).ceil() + 1.0).max(0.0) as usize;
        (from.min(n), to.min(n))
    }

    /// Nearest bar to x, if it exists.
    pub fn bar_at(&self, x: f64, n: usize) -> Option<usize> {
        let i = self.index_at(x).round();
        (i >= 0.0 && (i as usize) < n).then_some(i as usize)
    }

    pub fn pan(&mut self, dx: f64) {
        self.right -= dx / self.spacing;
    }

    /// Smallest spacing for a series of `n` bars: zooming out stops once all of it fits.
    pub fn min_spacing(&self, n: usize) -> f64 {
        (self.width / (n as f64 * 1.1 + 10.0)).clamp(MIN_SPACING, MAX_SPACING)
    }

    /// Multiply spacing by `factor`, keeping the bar under `anchor_x` in place.
    /// `n` is the series length, which bounds how far out it zooms.
    pub fn zoom(&mut self, factor: f64, anchor_x: f64, n: usize) {
        let anchor = self.index_at(anchor_x);
        self.spacing = (self.spacing * factor).clamp(self.min_spacing(n), MAX_SPACING);
        self.right = anchor - (anchor_x - self.width) / self.spacing;
    }

    /// Keep some data on screen: the last bar can move at most to the middle of the
    /// plot, and the first bar at most to the right quarter.
    pub fn clamp(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.spacing = self.spacing.max(self.min_spacing(n));
        let visible = self.width / self.spacing;
        let max_right = n as f64 - 1.0 + visible * 0.5;
        let min_right = (visible * 0.25).min(n as f64 - 1.0);
        self.right = self.right.clamp(min_right.min(max_right), max_right);
    }

    pub fn set_width(&mut self, width: f64) {
        self.width = width.max(1.0);
    }
}

/// Vertical camera for one price pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PriceScale {
    pub min: f64,
    pub max: f64,
    /// y of `max` (top of the price area).
    pub top: f64,
    /// y of `min`.
    pub bottom: f64,
}

impl PriceScale {
    /// Fit `[lo, hi]` into `[top, bottom]` with fractional padding above and below.
    pub fn fit(lo: f64, hi: f64, top: f64, bottom: f64, pad: f64) -> Self {
        let (mut lo, mut hi) = (lo, hi);
        if hi.is_nan() || lo.is_nan() || hi <= lo {
            let c = if lo.is_finite() { lo } else { 0.0 };
            let half = (c.abs() * 0.01).max(1e-6);
            lo = c - half;
            hi = c + half;
        }
        let p = (hi - lo) * pad;
        Self {
            min: lo - p,
            max: hi + p,
            top,
            bottom,
        }
    }

    pub fn y_of(&self, price: f64) -> f64 {
        self.bottom - (price - self.min) / (self.max - self.min) * (self.bottom - self.top)
    }

    pub fn price_at(&self, y: f64) -> f64 {
        self.min + (self.bottom - y) / (self.bottom - self.top) * (self.max - self.min)
    }

    /// Grid step and tick prices, at least `min_gap` pixels apart.
    pub fn ticks(&self, min_gap: f64) -> (f64, Vec<f64>) {
        let height = (self.bottom - self.top).abs().max(1.0);
        let raw = (self.max - self.min) * min_gap / height;
        let step = nice_step(raw);
        let first = (self.min / step).ceil() * step;
        let mut out = Vec::new();
        let mut v = first;
        while v <= self.max && out.len() < 200 {
            out.push(v);
            v = first + step * out.len() as f64;
        }
        (step, out)
    }
}

/// Round up to 1, 2, 2.5 or 5 × 10^k.
pub fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let nice = if n <= 1.0 {
        1.0
    } else if n <= 2.0 {
        2.0
    } else if n <= 2.5 {
        2.5
    } else if n <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

/// A label on the time axis.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeTick {
    pub index: usize,
    pub label: String,
    /// Year boundaries are drawn stronger.
    pub major: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Day,
    Month(u32),
    Year(i32),
}

/// Calendar-aligned time-axis labels for the visible bars, at least `min_gap` px apart.
///
/// `offset_secs` shifts UTC to the exchange's local date (e.g. +19800 for IST).
pub fn time_ticks(
    times: &[i64],
    scale: &TimeScale,
    offset_secs: i64,
    min_gap: f64,
) -> Vec<TimeTick> {
    let n = times.len();
    if n < 2 {
        return Vec::new();
    }
    let (from, to) = scale.visible(n);
    if from >= to {
        return Vec::new();
    }
    // Average spacing of bars in seconds, from the whole series.
    let secs_per_bar = ((times[n - 1] - times[0]) as f64 / (n - 1) as f64).max(1.0);
    let bars_per = |days: f64| days * 86_400.0 / secs_per_bar;
    let candidates = [
        (Unit::Day, bars_per(1.0)),
        (Unit::Month(1), bars_per(30.44)),
        (Unit::Month(3), bars_per(91.3)),
        (Unit::Month(6), bars_per(182.6)),
        (Unit::Year(1), bars_per(365.25)),
        (Unit::Year(2), bars_per(730.5)),
        (Unit::Year(5), bars_per(1826.0)),
        (Unit::Year(10), bars_per(3652.0)),
        (Unit::Year(25), bars_per(9131.0)),
    ];
    let unit = candidates
        .iter()
        .find(|(_, bars)| bars * scale.spacing >= min_gap)
        .map(|(u, _)| *u)
        .unwrap_or(Unit::Year(50));

    // Walk calendar boundaries (day, month, year starts) across the visible time range and
    // find each one's first bar by binary search. The cost depends on the number of
    // labels, not on the number of visible bars, so a million bars cost the same as a hundred.
    let from = from.max(1);
    let last_t = times[to - 1];
    let mut d = Date::from_unix(times[from - 1], offset_secs);
    let mut out: Vec<TimeTick> = Vec::new();
    let mut last_x = f64::NEG_INFINITY;
    let mut last_index = 0usize;
    for _ in 0..4096 {
        // Start of the next unit after date d, as a local date.
        let (y, m, day) = match unit {
            Unit::Day => (d.year, d.month, d.day + 1),
            Unit::Month(k) => {
                let mi = (d.year as i64 * 12 + d.month as i64 - 1).div_euclid(k as i64) * k as i64
                    + k as i64;
                (mi.div_euclid(12) as i32, (mi.rem_euclid(12) + 1) as u32, 1)
            }
            Unit::Year(k) => ((d.year.div_euclid(k) + 1) * k, 1, 1),
        };
        let days = days_from_civil(y, m, day);
        let boundary = days * 86_400 - offset_secs;
        if boundary > last_t {
            break;
        }
        d = crate::time::civil_from_days(days);
        let i = times.partition_point(|&t| t < boundary);
        if i == 0 || i >= to || i <= last_index {
            continue;
        }
        last_index = i;
        let x = scale.x_of(i as f64);
        if x - last_x < min_gap * 0.6 {
            continue;
        }
        let cur = Date::from_unix(times[i], offset_secs);
        let prev = Date::from_unix(times[i - 1], offset_secs);
        let year_change = cur.year != prev.year;
        let label = match unit {
            Unit::Day if cur.month != prev.month => {
                if year_change {
                    cur.year.to_string()
                } else {
                    cur.month_name().to_string()
                }
            }
            Unit::Day => cur.day.to_string(),
            Unit::Month(_) if year_change => cur.year.to_string(),
            Unit::Month(_) => cur.month_name().to_string(),
            Unit::Year(_) => cur.year.to_string(),
        };
        out.push(TimeTick {
            index: i,
            label,
            major: year_change,
        });
        last_x = x;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_anchor() {
        let mut s = TimeScale {
            right: 100.0,
            spacing: 10.0,
            width: 500.0,
        };
        let before = s.index_at(123.0);
        s.zoom(1.7, 123.0, 1000);
        assert!((s.index_at(123.0) - before).abs() < 1e-9);
        assert!((s.spacing - 17.0).abs() < 1e-12);
    }

    #[test]
    fn visible_and_hit() {
        let s = TimeScale {
            right: 99.0,
            spacing: 10.0,
            width: 100.0,
        };
        assert_eq!(s.visible(100), (89, 100));
        assert_eq!(s.bar_at(100.0, 100), Some(99));
        assert_eq!(s.bar_at(96.0, 100), Some(99));
        assert_eq!(s.bar_at(94.0, 100), Some(98));
        assert_eq!(s.bar_at(-2000.0, 100), None);
    }

    #[test]
    fn price_roundtrip_and_ticks() {
        let p = PriceScale::fit(100.0, 200.0, 10.0, 410.0, 0.0);
        assert!((p.y_of(150.0) - 210.0).abs() < 1e-9);
        assert!((p.price_at(p.y_of(173.2)) - 173.2).abs() < 1e-9);
        let (step, ticks) = p.ticks(50.0);
        assert_eq!(step, 20.0);
        assert_eq!(ticks.first(), Some(&100.0));
        assert_eq!(ticks.last(), Some(&200.0));
    }

    #[test]
    fn nice_steps() {
        assert_eq!(nice_step(0.7), 1.0);
        assert_eq!(nice_step(1.3), 2.0);
        assert_eq!(nice_step(2.3), 2.5);
        assert_eq!(nice_step(31.0), 50.0);
        assert_eq!(nice_step(70.0), 100.0);
    }

    #[test]
    fn year_ticks_on_daily_data() {
        // ~250 trading days a year, 12 years.
        let start = 1_262_304_000i64; // 2010-01-01
        let times: Vec<i64> = (0..3000).map(|i| start + (i as i64) * 126_230).collect();
        let s = TimeScale {
            right: 2999.0,
            spacing: 0.5,
            width: 1500.0,
        };
        let ticks = time_ticks(&times, &s, 0, 80.0);
        assert!(!ticks.is_empty());
        assert!(ticks.iter().all(|t| t.label.len() == 4 && t.major));
    }

    #[test]
    fn month_ticks_land_on_first_bar_of_month() {
        // Weekday-only daily bars starting Mon 2024-01-01 (UTC).
        let mut times = Vec::new();
        let mut day = crate::time::days_from_civil(2024, 1, 1);
        while times.len() < 300 {
            if (day + 4).rem_euclid(7) < 5 {
                times.push(day * 86_400);
            }
            day += 1;
        }
        let s = TimeScale {
            right: 299.0,
            spacing: 6.0,
            width: 1800.0,
        };
        let ticks = time_ticks(&times, &s, 0, 60.0);
        assert!(ticks.len() >= 8);
        for t in &ticks {
            let d = Date::from_unix(times[t.index], 0);
            let p = Date::from_unix(times[t.index - 1], 0);
            assert_ne!(d.month, p.month, "tick at {d:?} is not a month start");
        }
        assert!(ticks.iter().any(|t| t.label == "Feb"));
    }

    #[test]
    fn zoom_out_stops_when_everything_fits() {
        let mut s = TimeScale {
            right: 99.0,
            spacing: 5.0,
            width: 1000.0,
        };
        s.zoom(1e-6, 500.0, 1_000_000);
        assert!((s.spacing - s.min_spacing(1_000_000)).abs() < 1e-12);
        assert!(s.width / s.spacing >= 1_000_000.0);
    }
}
