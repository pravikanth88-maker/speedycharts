//! Whole-series operations on stored bars: resampling to a longer interval and
//! finding missing bars.

use crate::{Interval, Session};
use speedycharts_model::Bars;

/// Aggregate bars into `interval` bars of `session` (open of the first, highest high,
/// lowest low, close of the last, summed volume). Bars outside the session are left
/// out. For daily and longer source bars, use a session that is open all day
/// ([`Session::always`] with the exchange's offset), since daily bars are stamped at
/// midnight.
pub fn resample(bars: &Bars, interval: Interval, session: &Session) -> Bars {
    let mut out = Bars::default();
    for i in 0..bars.len() {
        let Some(start) = session.bar_start(interval, bars.time[i]) else {
            continue;
        };
        let n = out.len();
        if n > 0 && out.time[n - 1] == start {
            out.high[n - 1] = out.high[n - 1].max(bars.high[i]);
            out.low[n - 1] = out.low[n - 1].min(bars.low[i]);
            out.close[n - 1] = bars.close[i];
            out.volume[n - 1] += bars.volume[i];
        } else {
            out.push(
                start,
                bars.open[i],
                bars.high[i],
                bars.low[i],
                bars.close[i],
                bars.volume[i],
            );
        }
    }
    out
}

/// A stretch of expected bars that are missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// Start of the first and last missing bar (seconds, UTC).
    pub from: i64,
    pub to: i64,
    pub missing: usize,
}

/// Missing bars of a fixed-length interval between consecutive bars, counting only
/// times when `session` is open. Exchange holidays are not known here, so they show up
/// as gaps; that is for the caller to judge.
pub fn gaps(bars: &Bars, interval: Interval, session: &Session) -> Vec<Gap> {
    let Some(len) = interval.fixed_secs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for w in bars.time.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut t = a + len;
        let mut gap: Option<Gap> = None;
        // Jump over closed stretches (nights, weekends) to the next open bar time.
        while t < b {
            if session.contains(t) {
                let g = gap.get_or_insert(Gap {
                    from: t,
                    to: t,
                    missing: 0,
                });
                g.to = t;
                g.missing += 1;
                t += len;
            } else {
                let Some(open) = session.next_open(t) else {
                    break;
                };
                // The first bar time on the grid from `a` at or after the open.
                t = t.max(a + (open - a + len - 1).div_euclid(len) * len);
            }
        }
        out.extend(gap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(times: &[i64]) -> Bars {
        let mut b = Bars::default();
        for (i, &t) in times.iter().enumerate() {
            let p = 100.0 + i as f64;
            b.push(t, p, p + 1.0, p - 1.0, p + 0.5, 10.0);
        }
        b
    }

    // 2026-12-18 (Friday) 09:15 IST.
    const OPEN: i64 = 1_797_532_200 + 9 * 3600 + 15 * 60;

    #[test]
    fn resamples_minutes_to_session_aligned_hours() {
        let times: Vec<i64> = (0..375).map(|m| OPEN + m * 60).collect();
        let h = resample(&minutes(&times), Interval::Hours(1), &Session::nse());
        assert_eq!(h.len(), 7); // 09:15 … 15:15, the last one 15 minutes long
        assert_eq!(h.time[0], OPEN);
        assert_eq!(h.open[0], 100.0);
        assert_eq!(h.close[0], 100.0 + 59.0 + 0.5);
        assert_eq!(h.high[0], 100.0 + 59.0 + 1.0);
        assert_eq!(h.volume[0], 600.0);
        assert_eq!(h.volume[6], 150.0);
    }

    #[test]
    fn finds_missing_minutes_but_not_nights_or_weekends() {
        // Friday: minutes 0..10, then 20..375; Monday 09:15 next.
        let mut times: Vec<i64> = (0..10).chain(20..375).map(|m| OPEN + m * 60).collect();
        times.push(OPEN + 3 * 86_400);
        let g = gaps(&minutes(&times), Interval::Minutes(1), &Session::nse());
        assert_eq!(
            g,
            vec![Gap {
                from: OPEN + 600,
                to: OPEN + 19 * 60,
                missing: 10
            }]
        );
    }

    #[test]
    fn overnight_jump_lands_on_the_session_open() {
        // Last bar of Thursday 15:25, Friday's first bars at 09:15 and 09:25 (09:20 missing).
        let thu_last = OPEN - 86_400 + 370 * 60;
        let b = minutes(&[thu_last, OPEN, OPEN + 600]);
        let g = gaps(&b, Interval::Minutes(5), &Session::nse());
        assert_eq!(
            g,
            vec![Gap {
                from: OPEN + 300,
                to: OPEN + 300,
                missing: 1
            }]
        );
    }

    #[test]
    fn daily_gaps_count_weekdays_only() {
        // Daily bars stamped at local midnight: Mon 14 Dec and Fri 18 Dec 2026.
        let s = Session {
            open: 0,
            close: 86_400,
            ..Session::nse()
        };
        let mon = 1_797_532_200 - 4 * 86_400 - 19_800 + 19_800;
        let b = minutes(&[mon, mon + 4 * 86_400]);
        let g = gaps(&b, Interval::Days(1), &s);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].missing, 3); // Tue, Wed, Thu
    }
}
