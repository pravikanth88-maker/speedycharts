//! Time ↔ fractional bar index for the bars on screen.
//!
//! Drawings are anchored in time, so this is what puts one drawing at the same moment
//! on every timeframe. Between two bars the index is interpolated linearly, so the
//! mapping is continuous and invertible: a daily anchor lands inside its week on a
//! weekly chart and just before that day's open on an intraday chart. Past the last
//! bar, future bar times are projected from a calendar inferred from the bars
//! themselves (bar spacing, trading weekdays, intraday hours), so drawings can
//! extend into the future and land where those bars will appear.

const DAY: i64 = 86_400;
/// Future bars projected one by one; further out the average step is used.
const FUTURE: usize = 4_000;

/// How bars follow each other, inferred from their times.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Fixed length in seconds inside trading hours (intraday).
    Intraday(i64),
    Days(i64),
    Weeks(i64),
    Months(i64),
}

#[derive(Clone, Debug)]
pub struct TimeAxis {
    pub step: Step,
    /// Seconds to add to UTC for exchange-local time.
    pub utc_offset_secs: i64,
    /// Local weekdays (Monday first) that have bars.
    pub weekdays: [bool; 7],
    /// Intraday trading hours, seconds after local midnight (close exclusive).
    pub open: i64,
    pub close: i64,
    last: Option<i64>,
    future: Vec<i64>,
}

impl Default for TimeAxis {
    fn default() -> Self {
        Self {
            step: Step::Days(1),
            utc_offset_secs: 0,
            weekdays: [true; 7],
            open: 0,
            close: DAY,
            last: None,
            future: Vec::new(),
        }
    }
}

fn weekday(local_day: i64) -> usize {
    // 1970-01-01 was a Thursday; Monday = 0.
    (local_day + 3).rem_euclid(7) as usize
}

/// Civil date from days since 1970-01-01 (proleptic Gregorian).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_from(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl TimeAxis {
    /// Infer the calendar from bar open times (ascending) and the exchange offset.
    pub fn infer(times: &[i64], utc_offset_secs: i64) -> Self {
        let mut axis = TimeAxis {
            utc_offset_secs,
            ..Default::default()
        };
        // Look at the recent bars only: that is the calendar being projected.
        let recent = &times[times.len().saturating_sub(2_000)..];
        if recent.len() >= 2 {
            let mut d: Vec<i64> = recent
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|&d| d > 0)
                .collect();
            d.sort_unstable();
            let step = d.get(d.len() / 2).copied().unwrap_or(DAY);
            axis.step = if step >= 27 * DAY {
                Step::Months(((step as f64 / (30.44 * DAY as f64)).round() as i64).max(1))
            } else if step >= 7 * DAY && step % (7 * DAY) == 0 {
                Step::Weeks(step / (7 * DAY))
            } else if step >= DAY {
                Step::Days((step / DAY).max(1))
            } else {
                Step::Intraday(step.max(1))
            };
            let mut count = [0usize; 7];
            let (mut open, mut close) = (DAY, 0);
            for &t in recent {
                let local = t + utc_offset_secs;
                count[weekday(local.div_euclid(DAY))] += 1;
                if let Step::Intraday(s) = axis.step {
                    let sod = local.rem_euclid(DAY);
                    open = open.min(sod);
                    close = close.max(sod + s);
                }
            }
            // Daily bars on a calendar with weekends: weekdays with bars are the
            // trading days, but not a weekday with only the odd special session (NSE
            // opens on a few Saturdays). Weekly and monthly bars all start on one
            // weekday: keep every day.
            if matches!(axis.step, Step::Intraday(_) | Step::Days(_)) {
                let most = count.iter().copied().max().unwrap_or(0);
                axis.weekdays = count.map(|c| c > 0 && c * 5 >= most);
            }
            if let Step::Intraday(_) = axis.step {
                axis.open = open;
                axis.close = close.min(DAY);
            }
        }
        axis.project(times.last().copied());
        axis
    }

    /// Recompute the projected future when the last bar changes. Cheap to call often.
    pub fn project(&mut self, last: Option<i64>) {
        if last == self.last && !self.future.is_empty() {
            return;
        }
        self.last = last;
        self.future.clear();
        let Some(mut t) = last else { return };
        for _ in 0..FUTURE {
            t = self.next(t);
            self.future.push(t);
        }
    }

    fn trading(&self, local_day: i64) -> bool {
        !self.weekdays.iter().any(|&w| w) || self.weekdays[weekday(local_day)]
    }

    /// Open time of the bar after the one opening at `t`.
    pub fn next(&self, t: i64) -> i64 {
        let off = self.utc_offset_secs;
        match self.step {
            Step::Intraday(s) => {
                let n = t + s;
                let local = n + off;
                let (mut day, sod) = (local.div_euclid(DAY), local.rem_euclid(DAY));
                if sod >= self.open && sod < self.close && self.trading(day) {
                    return n;
                }
                if sod >= self.open {
                    day += 1;
                }
                for _ in 0..14 {
                    if self.trading(day) {
                        break;
                    }
                    day += 1;
                }
                day * DAY + self.open - off
            }
            Step::Days(n) => {
                let mut x = t + n * DAY;
                for _ in 0..14 {
                    if self.trading((x + off).div_euclid(DAY)) {
                        break;
                    }
                    x += DAY;
                }
                x
            }
            Step::Weeks(n) => t + n * 7 * DAY,
            Step::Months(n) => {
                let local = t + off;
                let (day, sod) = (local.div_euclid(DAY), local.rem_euclid(DAY));
                let (y, m, d) = civil(day);
                let idx = y * 12 + (m - 1) + n;
                let (y2, m2) = (idx.div_euclid(12), idx.rem_euclid(12) + 1);
                days_from(y2, m2, d.min(28)) * DAY + sod - off
            }
        }
    }

    /// Typical bar length in seconds (for extrapolation).
    pub fn typical(&self) -> f64 {
        match self.step {
            Step::Intraday(s) => s as f64,
            Step::Days(n) => n as f64 * DAY as f64,
            Step::Weeks(n) => (n * 7 * DAY) as f64,
            Step::Months(n) => n as f64 * 30.44 * DAY as f64,
        }
    }

    /// Bar `i`'s open time; negative and past-the-end indices are extrapolated.
    fn time_of(&self, times: &[i64], i: i64) -> f64 {
        let n = times.len() as i64;
        if n == 0 {
            return i as f64 * self.typical();
        }
        if i < 0 {
            let first = if n >= 2 {
                (times[1] - times[0]) as f64
            } else {
                self.typical()
            };
            return times[0] as f64 + i as f64 * first;
        }
        if i < n {
            return times[i as usize] as f64;
        }
        let k = (i - n) as usize;
        if k < self.future.len() {
            return self.future[k] as f64;
        }
        let (base, done) = match self.future.last() {
            Some(&f) => (f as f64, self.future.len()),
            None => (times[(n - 1) as usize] as f64, 0),
        };
        // Beyond the projection: the projection's average pace.
        let pace = if done > 0 {
            (base - times[(n - 1) as usize] as f64) / done as f64
        } else {
            self.typical()
        };
        base + (k + 1 - done) as f64 * pace
    }

    /// Fractional bar index of a moment.
    pub fn index_of(&self, times: &[i64], t: f64) -> f64 {
        let n = times.len();
        if n == 0 {
            return t / self.typical();
        }
        if t < times[0] as f64 {
            let a = self.time_of(times, -1);
            return -1.0 + (t - a) / (times[0] as f64 - a);
        }
        let i = times.partition_point(|&x| (x as f64) <= t);
        if i < n {
            // times[i - 1] <= t < times[i]
            let (a, b) = (times[i - 1] as f64, times[i] as f64);
            return (i - 1) as f64 + (t - a) / (b - a);
        }
        // At or after the last bar: walk the projection.
        let last = times[n - 1] as f64;
        let k = self.future.partition_point(|&x| (x as f64) <= t);
        if k < self.future.len() {
            let a = if k == 0 {
                last
            } else {
                self.future[k - 1] as f64
            };
            let b = self.future[k] as f64;
            return (n - 1 + k) as f64 + (t - a) / (b - a);
        }
        let base = (n - 1 + self.future.len()) as f64;
        let start = self.time_of(times, base as i64);
        let pace = self.time_of(times, base as i64 + 1) - start;
        base + (t - start) / pace
    }

    /// Moment at a fractional bar index.
    pub fn time_at(&self, times: &[i64], index: f64) -> f64 {
        let i = index.floor();
        let a = self.time_of(times, i as i64);
        let b = self.time_of(times, i as i64 + 1);
        a + (index - i) * (b - a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IST: i64 = 19_800;
    // Monday 2026-12-14 00:00 UTC.
    const MON: i64 = 1_797_206_400;

    fn nse_days(from: i64, weeks: i64) -> Vec<i64> {
        (0..weeks * 7)
            .map(|d| from + d * DAY)
            .filter(|&t| weekday((t + IST).div_euclid(DAY)) < 5)
            .collect()
    }

    fn nse_15m(from_day: i64, days: i64) -> Vec<i64> {
        let mut v = Vec::new();
        for d in 0..days {
            let day = from_day + d * DAY;
            if weekday((day + IST).div_euclid(DAY)) >= 5 {
                continue;
            }
            // 09:15 to 15:15 IST, 15-minute bars.
            let open = day + 9 * 3600 + 15 * 60 - IST;
            v.extend((0..25).map(|k| open + k * 900));
        }
        v
    }

    #[test]
    fn infers_calendars() {
        let a = TimeAxis::infer(&nse_days(MON - 70 * DAY, 10), IST);
        assert_eq!(a.step, Step::Days(1));
        assert_eq!(a.weekdays, [true, true, true, true, true, false, false]);
        let b = TimeAxis::infer(&nse_15m(MON - 21 * DAY, 21), IST);
        assert_eq!(b.step, Step::Intraday(900));
        assert_eq!((b.open, b.close), (9 * 3600 + 15 * 60, 15 * 3600 + 30 * 60));
        let w: Vec<i64> = (0..60).map(|k| MON - k * 7 * DAY).rev().collect();
        assert_eq!(TimeAxis::infer(&w, IST).step, Step::Weeks(1));
        let m: Vec<i64> = (0..40)
            .map(|k| days_from(2023 + k / 12, k % 12 + 1, 1) * DAY)
            .collect();
        let am = TimeAxis::infer(&m, 0);
        assert_eq!(am.step, Step::Months(1));
        assert_eq!(
            am.next(days_from(2026, 1, 1) * DAY),
            days_from(2026, 2, 1) * DAY
        );
    }

    #[test]
    fn special_weekend_sessions_are_not_trading_days() {
        let mut days = nse_days(MON - 70 * DAY * 7, 70);
        // Two special Saturday sessions in the history.
        days.push(MON - 21 * DAY - 2 * DAY);
        days.push(MON - 49 * DAY - 2 * DAY);
        days.sort_unstable();
        assert!(
            days.iter()
                .filter(|&&t| weekday((t + IST).div_euclid(DAY)) == 5)
                .count()
                == 2
        );
        let a = TimeAxis::infer(&days, IST);
        assert_eq!(a.weekdays, [true, true, true, true, true, false, false]);
    }

    #[test]
    fn projects_trading_days_and_hours() {
        let days = nse_days(MON - 70 * DAY, 10);
        let a = TimeAxis::infer(&days, IST);
        // Friday's next bar is Monday.
        let fri = MON + 4 * DAY;
        assert_eq!(a.next(fri), MON + 7 * DAY);
        let i = nse_15m(MON - 21 * DAY, 21);
        let b = TimeAxis::infer(&i, IST);
        let last_fri = MON + 4 * DAY + 15 * 3600 + 15 * 60 - IST;
        // 15:15 Friday → 09:15 Monday.
        assert_eq!(b.next(last_fri), MON + 7 * DAY + 9 * 3600 + 15 * 60 - IST);
        assert_eq!(b.next(last_fri - 900), last_fri);
    }

    #[test]
    fn index_and_time_round_trip_everywhere() {
        let times = nse_15m(MON - 21 * DAY, 21);
        let a = TimeAxis::infer(&times, IST);
        let n = times.len() as f64;
        for idx in [
            -50.5,
            -1.0,
            0.0,
            3.25,
            n - 1.0,
            n - 0.5,
            n + 10.75,
            n + 3_999.5,
            n + 9_000.0,
        ] {
            let t = a.time_at(&times, idx);
            let back = a.index_of(&times, t);
            assert!((back - idx).abs() < 1e-6, "{idx} -> {t} -> {back}");
        }
        // Bar open times map to whole indices, including projected ones.
        assert_eq!(a.index_of(&times, times[7] as f64), 7.0);
        let next = a.next(*times.last().unwrap());
        assert_eq!(a.index_of(&times, next as f64), n);
    }

    #[test]
    fn a_daily_anchor_keeps_its_time_across_timeframes() {
        // Daily bars at UTC midnight, weekly bars on Mondays, 15-minute bars in IST hours.
        let daily = nse_days(MON - 7 * 7 * DAY, 8);
        let weekly: Vec<i64> = (0..8).map(|k| MON - (7 - k) * 7 * DAY).collect();
        let intraday = nse_15m(MON - 7 * 7 * DAY, 8 * 7);
        let wed = MON - 2 * 7 * DAY + 2 * DAY; // a Wednesday two weeks back
        let price = 25_000.0;
        for times in [&daily, &weekly, &intraday] {
            let a = TimeAxis::infer(times, IST);
            let i = a.index_of(times, wed as f64);
            // Same moment comes back on every timeframe.
            assert!((a.time_at(times, i) - wed as f64).abs() < 1e-3);
            let _ = price;
        }
        // On weekly it sits 2/7 into its week's bar.
        let aw = TimeAxis::infer(&weekly, IST);
        assert!((aw.index_of(&weekly, wed as f64) - (5.0 + 2.0 / 7.0)).abs() < 1e-9);
        // On 15-minute it sits after Tuesday's last bar, before Wednesday's open.
        let ai = TimeAxis::infer(&intraday, IST);
        let i = ai.index_of(&intraday, wed as f64);
        let open_wed = intraday.partition_point(|&t| t < wed) as f64;
        assert!(i > open_wed - 1.0 && i < open_wed);
    }
}
