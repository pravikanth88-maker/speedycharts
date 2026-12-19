//! Bar intervals and trading sessions: which bar a moment belongs to.

use speedycharts_model::time::{civil_from_days, days_from_civil};

const DAY: i64 = 86_400;

/// A bar interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interval {
    Seconds(u32),
    Minutes(u32),
    Hours(u32),
    Days(u32),
    Weeks(u32),
    Months(u32),
}

impl Interval {
    /// Parse "1s", "15m", "4h", "1d", "1w" or "1M" (months are upper-case M).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let unit = s.chars().last()?;
        let n: u32 = s[..s.len() - unit.len_utf8()]
            .parse()
            .ok()
            .filter(|&n| n > 0)?;
        Some(match unit {
            's' => Self::Seconds(n),
            'm' => Self::Minutes(n),
            'h' | 'H' => Self::Hours(n),
            'd' | 'D' => Self::Days(n),
            'w' | 'W' => Self::Weeks(n),
            'M' => Self::Months(n),
            _ => return None,
        })
    }

    /// Length in seconds, for intervals of fixed length (up to days).
    pub fn fixed_secs(self) -> Option<i64> {
        match self {
            Self::Seconds(n) => Some(n as i64),
            Self::Minutes(n) => Some(n as i64 * 60),
            Self::Hours(n) => Some(n as i64 * 3600),
            Self::Days(n) => Some(n as i64 * DAY),
            Self::Weeks(n) => Some(n as i64 * 7 * DAY),
            Self::Months(_) => None,
        }
    }

    fn intraday(self) -> bool {
        matches!(self, Self::Seconds(_) | Self::Minutes(_) | Self::Hours(_))
    }
}

/// When an exchange trades, in its local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// Seconds to add to UTC for local time (IST = 19800).
    pub utc_offset_secs: i64,
    /// Session open and close, seconds after local midnight (close is exclusive).
    pub open: i64,
    pub close: i64,
    /// Trading days, Monday first.
    pub weekdays: [bool; 7],
}

impl Session {
    /// Trades around the clock, every day (crypto). Local time only affects where
    /// daily and longer bars start.
    pub fn always(utc_offset_secs: i64) -> Self {
        Self {
            utc_offset_secs,
            open: 0,
            close: DAY,
            weekdays: [true; 7],
        }
    }

    /// NSE cash and F&O: 09:15–15:30 IST, Monday to Friday (holidays are not known here;
    /// a holiday simply has no ticks).
    pub fn nse() -> Self {
        Self {
            utc_offset_secs: 19_800,
            open: 9 * 3600 + 15 * 60,
            close: 15 * 3600 + 30 * 60,
            weekdays: [true, true, true, true, true, false, false],
        }
    }

    fn local_day(&self, t: i64) -> (i64, i64) {
        let local = t + self.utc_offset_secs;
        let day = local.div_euclid(DAY);
        (day, local - day * DAY)
    }

    /// Whether the market is open at `t` (seconds, UTC).
    pub fn contains(&self, t: i64) -> bool {
        let (day, sod) = self.local_day(t);
        let weekday = (day + 3).rem_euclid(7) as usize; // 1970-01-01 was a Thursday
        self.weekdays[weekday] && sod >= self.open && sod < self.close
    }

    /// The first time at or after `t` when the market is open (seconds, UTC), or None
    /// if it never opens.
    pub fn next_open(&self, t: i64) -> Option<i64> {
        if self.contains(t) {
            return Some(t);
        }
        if self.open >= self.close || !self.weekdays.contains(&true) {
            return None;
        }
        let (day, sod) = self.local_day(t);
        for d in 0..8 {
            let day = day + d;
            let weekday = (day + 3).rem_euclid(7) as usize;
            if !self.weekdays[weekday] || (d == 0 && sod >= self.close) {
                continue;
            }
            let local = day * DAY
                + if d == 0 {
                    self.open.max(sod)
                } else {
                    self.open
                };
            return Some(local - self.utc_offset_secs);
        }
        None
    }

    /// Start (seconds, UTC) of the bar that contains `t`, or None outside the session.
    /// Intraday bars are counted from the session open, so NSE hourly bars start at
    /// 09:15, 10:15, …; the last bar of a session may be shorter.
    pub fn bar_start(&self, interval: Interval, t: i64) -> Option<i64> {
        if !self.contains(t) {
            return None;
        }
        let (day, sod) = self.local_day(t);
        let off = self.utc_offset_secs;
        let local_start = match interval {
            _ if interval.intraday() => {
                let len = interval.fixed_secs()?;
                day * DAY + self.open + (sod - self.open).div_euclid(len) * len
            }
            Interval::Days(n) => (day - day.rem_euclid(n as i64)) * DAY,
            Interval::Weeks(n) => {
                let monday = day - (day + 3).rem_euclid(7);
                // Count weeks from the first Monday after the epoch, 1970-01-05.
                let weeks = (monday - 4).div_euclid(7);
                (4 + (weeks - weeks.rem_euclid(n as i64)) * 7) * DAY
            }
            Interval::Months(n) => {
                let d = civil_from_days(day);
                let index = d.year as i64 * 12 + (d.month as i64 - 1);
                let index = index - index.rem_euclid(n as i64);
                let (y, m) = (
                    index.div_euclid(12) as i32,
                    (index.rem_euclid(12) + 1) as u32,
                );
                days_from_civil(y, m, 1) * DAY
            }
            _ => unreachable!("intraday handled above"),
        };
        Some(local_start - off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::time::Date;

    // 2026-12-18 (a Friday) 10:20:30 IST.
    const T: i64 = 1_797_532_200 + 10 * 3600 + 20 * 60 + 30;

    #[test]
    fn parses_intervals() {
        assert_eq!(Interval::parse("1s"), Some(Interval::Seconds(1)));
        assert_eq!(Interval::parse("15m"), Some(Interval::Minutes(15)));
        assert_eq!(Interval::parse("1M"), Some(Interval::Months(1)));
        assert_eq!(Interval::parse("0m"), None);
        assert_eq!(Interval::parse("5x"), None);
        assert_eq!(Interval::parse(""), None);
    }

    #[test]
    fn nse_hourly_bars_start_at_session_open() {
        let s = Session::nse();
        let start = s.bar_start(Interval::Hours(1), T).unwrap();
        assert_eq!(speedycharts_model::time::hhmm(start, 19_800), "10:15");
        let m5 = s.bar_start(Interval::Minutes(5), T).unwrap();
        assert_eq!(speedycharts_model::time::hhmm(m5, 19_800), "10:20");
        // Before the open, after the close and on Saturday: no bar.
        assert_eq!(s.bar_start(Interval::Minutes(1), T - 2 * 3600), None);
        assert_eq!(s.bar_start(Interval::Minutes(1), T + 6 * 3600), None);
        assert_eq!(s.bar_start(Interval::Minutes(1), T + 86_400), None);
    }

    #[test]
    fn daily_weekly_monthly_bars_start_at_local_midnight() {
        let s = Session::always(19_800);
        let d = s.bar_start(Interval::Days(1), T).unwrap();
        assert_eq!(speedycharts_model::time::hhmm(d, 19_800), "00:00");
        assert_eq!(Date::from_unix(d, 19_800).day, 18);
        let w = s.bar_start(Interval::Weeks(1), T).unwrap();
        assert_eq!(Date::from_unix(w, 19_800).day, 14); // Monday 14 Dec
        let m = s.bar_start(Interval::Months(1), T).unwrap();
        let md = Date::from_unix(m, 19_800);
        assert_eq!((md.month, md.day), (12, 1));
        let q = s.bar_start(Interval::Months(3), T).unwrap();
        assert_eq!(Date::from_unix(q, 19_800).month, 10);
    }

    #[test]
    fn seconds_align_to_the_clock() {
        let s = Session::always(0);
        assert_eq!(
            s.bar_start(Interval::Seconds(5), 1_000_003),
            Some(1_000_000)
        );
        assert_eq!(
            s.bar_start(Interval::Seconds(1), 1_000_003),
            Some(1_000_003)
        );
    }
}
