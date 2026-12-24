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

/// How prices map to height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleMode {
    #[default]
    Linear,
    /// Equal heights for equal percentage moves. Needs positive prices; falls back
    /// to linear otherwise.
    Log,
    /// Linear, labelled as % change from a reference price (the first visible close).
    Percent,
    /// The same, with the reference price as 100.
    Indexed,
}

impl ScaleMode {
    /// Whether prices are shown relative to where the view starts.
    pub fn relative(self) -> bool {
        matches!(self, Self::Percent | Self::Indexed)
    }
}

/// Vertical camera for one pane. `min` and `max` are in scale units: prices for
/// linear and percent, natural log of price for log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PriceScale {
    pub min: f64,
    pub max: f64,
    /// y of `max` (top of the area).
    pub top: f64,
    /// y of `min`.
    pub bottom: f64,
    pub mode: ScaleMode,
    /// Reference price for percent labels.
    pub reference: f64,
}

/// A labelled grid line.
#[derive(Clone, Debug, PartialEq)]
pub struct PriceTick {
    pub price: f64,
    pub label: String,
}

impl PriceScale {
    /// Fit `[lo, hi]` into `[top, bottom]` with fractional padding above and below,
    /// as a linear scale.
    pub fn fit(lo: f64, hi: f64, top: f64, bottom: f64, pad: f64) -> Self {
        Self::fit_mode(lo, hi, top, bottom, pad, ScaleMode::Linear, 0.0)
    }

    /// Fit `[lo, hi]` with the given mode. `reference` is used by percent mode.
    pub fn fit_mode(
        lo: f64,
        hi: f64,
        top: f64,
        bottom: f64,
        pad: f64,
        mode: ScaleMode,
        reference: f64,
    ) -> Self {
        let mode = if mode == ScaleMode::Log && !(lo > 0.0 && hi > 0.0) {
            ScaleMode::Linear
        } else {
            mode
        };
        let (mut lo, mut hi) = if mode == ScaleMode::Log {
            (lo.ln(), hi.ln())
        } else {
            (lo, hi)
        };
        if hi.is_nan() || lo.is_nan() || hi <= lo {
            let c = if lo.is_finite() { lo } else { 0.0 };
            let half = if mode == ScaleMode::Log {
                0.01
            } else {
                (c.abs() * 0.01).max(1e-6)
            };
            lo = c - half;
            hi = c + half;
        }
        let p = (hi - lo) * pad;
        let reference = if reference.is_finite() && reference != 0.0 {
            reference
        } else {
            1.0
        };
        Self {
            min: lo - p,
            max: hi + p,
            top,
            bottom,
            mode,
            reference,
        }
    }

    /// Scale units of a price.
    pub fn to_units(&self, price: f64) -> f64 {
        match self.mode {
            ScaleMode::Log => price.ln(),
            _ => price,
        }
    }

    pub fn from_units(&self, v: f64) -> f64 {
        match self.mode {
            ScaleMode::Log => v.exp(),
            _ => v,
        }
    }

    /// Stretch around the middle: `factor` > 1 shows a wider range.
    pub fn stretch(&mut self, factor: f64) {
        let mid = (self.min + self.max) * 0.5;
        let half = (self.max - self.min) * 0.5 * factor;
        self.min = mid - half;
        self.max = mid + half;
    }

    pub fn y_of(&self, price: f64) -> f64 {
        let v = self.to_units(price);
        self.bottom - (v - self.min) / (self.max - self.min) * (self.bottom - self.top)
    }

    pub fn price_at(&self, y: f64) -> f64 {
        self.from_units(
            self.min + (self.bottom - y) / (self.bottom - self.top) * (self.max - self.min),
        )
    }

    /// Linear grid step and tick prices, at least `min_gap` pixels apart. For log and
    /// percent scales use [`PriceScale::grid`].
    pub fn ticks(&self, min_gap: f64) -> (f64, Vec<f64>) {
        let height = (self.bottom - self.top).abs().max(1.0);
        let raw = (self.max - self.min) * min_gap / height;
        let step = nice_step(raw);
        (step, stepped(self.min, self.max, step))
    }

    /// Labelled grid lines for any mode, at least `min_gap` pixels apart.
    /// `price_label` formats a price given the grid step.
    pub fn grid(&self, min_gap: f64, price_label: impl Fn(f64, f64) -> String) -> Vec<PriceTick> {
        let height = (self.bottom - self.top).abs().max(1.0);
        match self.mode {
            ScaleMode::Linear => {
                let (step, ticks) = self.ticks(min_gap);
                ticks
                    .into_iter()
                    .map(|p| PriceTick {
                        price: p,
                        label: price_label(p, step),
                    })
                    .collect()
            }
            ScaleMode::Percent | ScaleMode::Indexed => {
                let r = self.reference;
                let pct = |p: f64| (p / r - 1.0) * 100.0;
                let (a, b) = (pct(self.min), pct(self.max));
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                let step = nice_step((hi - lo) * min_gap / height);
                let decimals = crate::format::decimals_for_step(step);
                stepped(lo, hi, step)
                    .into_iter()
                    .map(|q| {
                        let q = if q.abs() < step * 1e-6 { 0.0 } else { q };
                        PriceTick {
                            price: r * (1.0 + q / 100.0),
                            label: if self.mode == ScaleMode::Indexed {
                                format!("{:.*}", decimals, 100.0 + q)
                            } else {
                                format!("{}{:.*}%", if q > 0.0 { "+" } else { "" }, decimals, q)
                            },
                        }
                    })
                    .collect()
            }
            ScaleMode::Log => {
                let (lo, hi) = (self.min.exp(), self.max.exp());
                if hi / lo < 4.0 {
                    // Narrow range: ordinary steps, placed on the log scale.
                    let step = nice_step((hi - lo) * min_gap / height);
                    return stepped(lo, hi, step)
                        .into_iter()
                        .map(|p| PriceTick {
                            price: p,
                            label: price_label(p, step),
                        })
                        .collect();
                }
                // 1-2-5 per decade, thinned to keep labels apart.
                let mut out: Vec<PriceTick> = Vec::new();
                let mut last_y = f64::INFINITY;
                let mut decade = 10f64.powf(lo.log10().floor());
                while decade <= hi && out.len() < 200 {
                    for m in [1.0, 2.0, 5.0] {
                        let p = decade * m;
                        if p < lo * (1.0 - 1e-9) || p > hi * (1.0 + 1e-9) {
                            continue;
                        }
                        let y = self.y_of(p);
                        if last_y - y >= min_gap * 0.8 {
                            out.push(PriceTick {
                                price: p,
                                label: price_label(p, p * 0.1),
                            });
                            last_y = y;
                        }
                    }
                    decade *= 10.0;
                }
                out
            }
        }
    }
}

/// Multiples of `step` within `[lo, hi]`.
fn stepped(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let first = (lo / step).ceil() * step;
    let mut out = Vec::new();
    let mut v = first;
    while v <= hi && out.len() < 200 {
        out.push(v);
        v = first + step * out.len() as f64;
    }
    out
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
    Minute(i64),
    Hour(i64),
    /// Every k-th day of the month (1, 1+k, 1+2k, …), restarting each month.
    Day(u32),
    Month(u32),
    Year(i32),
}

impl Unit {
    fn seconds(self) -> f64 {
        match self {
            Unit::Minute(k) => (k * 60) as f64,
            Unit::Hour(k) => (k * 3600) as f64,
            Unit::Day(k) => k as f64 * 86_400.0,
            Unit::Month(k) => k as f64 * 30.44 * 86_400.0,
            Unit::Year(k) => k as f64 * 365.25 * 86_400.0,
        }
    }

    fn intraday(self) -> bool {
        matches!(self, Unit::Minute(_) | Unit::Hour(_))
    }
}

/// Typical gap between consecutive bars in seconds (median of a sample), e.g. 60 for
/// 1-minute bars even though nights and weekends make the average much larger.
pub fn median_interval(times: &[i64]) -> f64 {
    let n = times.len();
    if n < 2 {
        return 86_400.0;
    }
    let samples = (n - 1).min(1001);
    // Evenly spaced sample of gaps: i runs from 1 to n - 1.
    let mut d: Vec<i64> = (0..samples)
        .map(|j| {
            let i = 1 + j * (n - 1) / samples;
            times[i] - times[i - 1]
        })
        .collect();
    d.sort_unstable();
    d[d.len() / 2].max(1) as f64
}

/// Whether bars are shorter than a day (so labels need a time of day).
pub fn is_intraday(times: &[i64]) -> bool {
    median_interval(times) < 43_200.0
}

/// Calendar-aligned time-axis labels for the visible bars, at least `min_gap` px apart.
///
/// `offset_secs` shifts UTC to the exchange's local time (e.g. +19800 for IST).
/// Walks unit boundaries (minute, hour, day, month, year starts) and finds each one's
/// first bar by binary search, jumping over nights, weekends and other gaps. The cost
/// depends on the number of labels, not on the number of visible bars.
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
    let median = median_interval(times);
    let average = ((times[n - 1] - times[0]) as f64 / (n - 1) as f64).max(1.0);
    let candidates = [
        Unit::Minute(1),
        Unit::Minute(5),
        Unit::Minute(15),
        Unit::Minute(30),
        Unit::Hour(1),
        Unit::Hour(2),
        Unit::Day(1),
        Unit::Day(2),
        Unit::Day(5),
        Unit::Day(10),
        Unit::Day(15),
        Unit::Month(1),
        Unit::Month(3),
        Unit::Month(6),
        Unit::Year(1),
        Unit::Year(2),
        Unit::Year(5),
        Unit::Year(10),
        Unit::Year(25),
        Unit::Year(50),
        Unit::Year(100),
        Unit::Year(250),
        Unit::Year(500),
    ];
    let bars_per = |u: Unit| {
        if u.intraday() {
            u.seconds() / median
        } else {
            u.seconds() / average
        }
    };
    let unit = candidates
        .iter()
        .copied()
        .filter(|u| !u.intraday() || median < u.seconds())
        .find(|&u| bars_per(u) * scale.spacing >= min_gap)
        .unwrap_or(Unit::Year(1000));

    // First boundary strictly after UTC time `t`, as UTC seconds.
    let next_boundary = |t: i64| -> i64 {
        let local = t + offset_secs;
        let local_next = match unit {
            Unit::Minute(k) | Unit::Hour(k) => {
                let step = if matches!(unit, Unit::Minute(_)) {
                    k * 60
                } else {
                    k * 3600
                };
                (local.div_euclid(step) + 1) * step
            }
            Unit::Day(1) => (local.div_euclid(86_400) + 1) * 86_400,
            Unit::Day(k) => {
                // Next day numbered 1, 1+k, 1+2k, … in this month, else the 1st of next month.
                let d = Date::from_unix(local, 0);
                let next = (d.day - 1) / k * k + k + 1;
                let month_len =
                    days_from_civil(d.year, d.month + 1, 1) - days_from_civil(d.year, d.month, 1);
                let days = if (next as i64) <= month_len && month_len - next as i64 >= k as i64 / 2
                {
                    days_from_civil(d.year, d.month, next)
                } else {
                    days_from_civil(d.year, d.month + 1, 1)
                };
                days * 86_400
            }
            Unit::Month(k) => {
                let d = Date::from_unix(local, 0);
                let mi = (d.year as i64 * 12 + d.month as i64 - 1).div_euclid(k as i64) * k as i64
                    + k as i64;
                days_from_civil(mi.div_euclid(12) as i32, (mi.rem_euclid(12) + 1) as u32, 1)
                    * 86_400
            }
            Unit::Year(k) => {
                let d = Date::from_unix(local, 0);
                days_from_civil((d.year.div_euclid(k) + 1) * k, 1, 1) * 86_400
            }
        };
        local_next - offset_secs
    };

    let last_t = times[to - 1];
    let mut cursor = times[from.max(1) - 1];
    let mut out: Vec<TimeTick> = Vec::new();
    let mut last_x = f64::NEG_INFINITY;
    let mut last_index = 0usize;
    for _ in 0..4096 {
        let boundary = next_boundary(cursor);
        if boundary > last_t {
            break;
        }
        let i = times.partition_point(|&t| t < boundary);
        if i >= to {
            break;
        }
        // Jump over gaps: the next boundary is searched after this bar's time.
        cursor = boundary.max(times[i]);
        if i == 0 || i <= last_index {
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
        let month_change = year_change || cur.month != prev.month;
        let (label, major) = if unit.intraday() {
            if cur != prev {
                let label = if year_change {
                    cur.year.to_string()
                } else if month_change {
                    cur.month_name().to_string()
                } else {
                    cur.day.to_string()
                };
                (label, true)
            } else {
                (crate::time::hhmm(times[i], offset_secs), false)
            }
        } else {
            let label = match unit {
                Unit::Day(_) if month_change => {
                    if year_change {
                        cur.year.to_string()
                    } else {
                        cur.month_name().to_string()
                    }
                }
                Unit::Day(_) => cur.day.to_string(),
                Unit::Month(_) if year_change => cur.year.to_string(),
                Unit::Month(_) => cur.month_name().to_string(),
                _ => cur.year.to_string(),
            };
            (label, year_change)
        };
        out.push(TimeTick {
            index: i,
            label,
            major,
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
    fn log_scale_maps_equal_ratios_to_equal_heights() {
        let p = PriceScale::fit_mode(100.0, 10_000.0, 0.0, 400.0, 0.0, ScaleMode::Log, 0.0);
        assert!((p.y_of(1000.0) - 200.0).abs() < 1e-9);
        assert!((p.price_at(p.y_of(2345.0)) - 2345.0).abs() < 1e-6);
        let g = p.grid(30.0, |v, _| format!("{v}"));
        let prices: Vec<f64> = g.iter().map(|t| t.price).collect();
        assert!(prices.contains(&1000.0) && prices.contains(&100.0) && prices.contains(&10_000.0));
        // Non-positive prices fall back to linear.
        let q = PriceScale::fit_mode(-5.0, 10.0, 0.0, 100.0, 0.0, ScaleMode::Log, 0.0);
        assert_eq!(q.mode, ScaleMode::Linear);
    }

    #[test]
    fn percent_labels_are_relative_to_reference() {
        let p = PriceScale::fit_mode(90.0, 120.0, 0.0, 300.0, 0.0, ScaleMode::Percent, 100.0);
        let g = p.grid(40.0, |v, _| format!("{v}"));
        assert!(
            g.iter()
                .any(|t| t.label == "0%" && (t.price - 100.0).abs() < 1e-9)
        );
        assert!(g.iter().any(|t| t.label.starts_with('+')));
        assert!(g.iter().any(|t| t.label.starts_with('-')));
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
            if (1..=5).contains(&(day + 4).rem_euclid(7)) {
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
        // Month starts carry the month name, on the first trading day of the month.
        for t in ticks.iter().filter(|t| t.label.len() == 3) {
            let d = Date::from_unix(times[t.index], 0);
            let p = Date::from_unix(times[t.index - 1], 0);
            assert_ne!(d.month, p.month, "tick at {d:?} is not a month start");
        }
        assert!(ticks.iter().any(|t| t.label == "Feb"));
    }

    #[test]
    fn intraday_ticks_show_times_and_day_starts() {
        // Two sessions of 1-minute bars, 09:15-15:29 IST, on consecutive days.
        let ist = 19_800;
        let mut times = Vec::new();
        for day in [
            crate::time::days_from_civil(2026, 12, 17),
            crate::time::days_from_civil(2026, 12, 18),
        ] {
            let open = day * 86_400 + 9 * 3600 + 15 * 60 - ist;
            times.extend((0..375).map(|m| open + m * 60));
        }
        assert_eq!(median_interval(&times), 60.0);
        assert!(is_intraday(&times));
        let s = TimeScale {
            right: 749.0,
            spacing: 2.0,
            width: 1500.0,
        };
        let ticks = time_ticks(&times, &s, ist, 60.0);
        assert!(ticks.iter().any(|t| t.label == "10:00"), "{ticks:?}");
        let day = ticks.iter().find(|t| t.major).expect("a day-start tick");
        assert_eq!(day.index, 375);
        assert_eq!(day.label, "18");
    }

    #[test]
    fn multi_day_steps_fill_the_gap_between_days_and_months() {
        let ist = 19_800;
        let mut times = Vec::new();
        let mut day = crate::time::days_from_civil(2026, 7, 1);
        while times.len() < 375 * 30 {
            if (1..=5).contains(&(day + 4).rem_euclid(7)) {
                let open = day * 86_400 + 9 * 3600 + 15 * 60 - ist;
                times.extend((0..375).map(|m| open + m * 60));
            }
            day += 1;
        }
        let n = times.len();
        // About three weeks on screen: too tight for daily labels, too wide for monthly.
        let s = TimeScale {
            right: (n - 1) as f64,
            spacing: 0.2,
            width: 1500.0,
        };
        let ticks = time_ticks(&times, &s, ist, 90.0);
        assert!(ticks.len() >= 3, "{ticks:?}");
        assert!(ticks.iter().any(|t| t.label == "Aug"), "{ticks:?}");
        // Labels at least 0.6 × min_gap apart, and day numbers in between months.
        for w in ticks.windows(2) {
            assert!(s.x_of(w[1].index as f64) - s.x_of(w[0].index as f64) >= 54.0);
        }
        assert!(
            ticks.iter().any(|t| t.label.parse::<u32>().is_ok()),
            "{ticks:?}"
        );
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
