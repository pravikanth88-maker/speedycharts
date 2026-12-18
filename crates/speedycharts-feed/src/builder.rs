//! Tick → bar aggregation.

use crate::{Bar, Interval, Session, Tick};

/// Bars produced since the last [`BarBuilder::take`]: bars that closed, in order, and
/// the bar still forming.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Updates {
    pub closed: Vec<Bar>,
    pub forming: Option<Bar>,
}

impl Updates {
    pub fn is_empty(&self) -> bool {
        self.closed.is_empty() && self.forming.is_none()
    }
}

/// Builds bars of one interval from a stream of trades. O(1) per tick; output is
/// collected until the consumer takes it (once per frame), so a burst of ticks costs
/// one chart update.
#[derive(Clone, Debug)]
pub struct BarBuilder {
    interval: Interval,
    session: Session,
    /// Emit flat, zero-volume bars for intervals without trades (as exchanges such as
    /// Binance do in their own bar history), so live and history line up.
    fill_gaps: bool,
    current: Option<Bar>,
    closed: Vec<Bar>,
    changed: bool,
    /// Ticks older than the forming bar (dropped).
    pub late: u64,
    /// Ticks outside the session or with an invalid price (dropped).
    pub rejected: u64,
}

/// At most this many empty bars are filled in one gap (a long outage is a gap, not a
/// flat line).
const MAX_FILL: usize = 3600;

impl BarBuilder {
    pub fn new(interval: Interval, session: Session, fill_gaps: bool) -> Self {
        Self {
            interval,
            session,
            fill_gaps,
            current: None,
            closed: Vec::new(),
            changed: false,
            late: 0,
            rejected: 0,
        }
    }

    pub fn interval(&self) -> Interval {
        self.interval
    }

    /// Continue from a bar loaded from history (usually the newest one, which may
    /// still be forming). Ticks that belong to it update it.
    pub fn seed(&mut self, bar: Bar) {
        self.current = Some(bar);
    }

    /// The bar a tick at `time_ms` falls in, if the session is open.
    pub fn bar_start(&self, time_ms: i64) -> Option<i64> {
        self.session
            .bar_start(self.interval, time_ms.div_euclid(1000))
    }

    pub fn push(&mut self, t: &Tick) {
        if !(t.price.is_finite() && t.price > 0.0) || !t.size.is_finite() {
            self.rejected += 1;
            return;
        }
        let Some(start) = self.bar_start(t.time_ms) else {
            self.rejected += 1;
            return;
        };
        match &mut self.current {
            Some(b) if start == b.time => {
                b.high = b.high.max(t.price);
                b.low = b.low.min(t.price);
                b.close = t.price;
                b.volume += t.size;
            }
            Some(b) if start < b.time => {
                self.late += 1;
                return;
            }
            Some(b) => {
                let prev = *b;
                self.closed.push(prev);
                if self.fill_gaps
                    && let Some(len) = self.interval.fixed_secs()
                {
                    let mut next = prev.time + len;
                    let mut filled = 0;
                    while next < start && filled < MAX_FILL {
                        if self.session.contains(next) {
                            self.closed.push(Bar::flat(next, prev.close));
                            filled += 1;
                        }
                        next += len;
                    }
                }
                *b = Bar::open_with(start, t);
            }
            None => self.current = Some(Bar::open_with(start, t)),
        }
        self.changed = true;
    }

    /// Everything produced since the last call. `forming` is set only if it changed.
    pub fn take(&mut self) -> Updates {
        let changed = std::mem::take(&mut self.changed);
        Updates {
            closed: std::mem::take(&mut self.closed),
            forming: if changed { self.current } else { None },
        }
    }

    /// The bar currently forming, if any.
    pub fn forming(&self) -> Option<Bar> {
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(time_ms: i64, price: f64, size: f64) -> Tick {
        Tick {
            time_ms,
            price,
            size,
        }
    }

    #[test]
    fn aggregates_ohlcv_and_closes_on_the_next_interval() {
        let mut b = BarBuilder::new(Interval::Seconds(1), Session::always(0), false);
        b.push(&tick(10_000, 100.0, 1.0));
        b.push(&tick(10_400, 102.0, 2.0));
        b.push(&tick(10_999, 99.0, 0.5));
        let u = b.take();
        assert!(u.closed.is_empty());
        assert_eq!(
            u.forming,
            Some(Bar {
                time: 10,
                open: 100.0,
                high: 102.0,
                low: 99.0,
                close: 99.0,
                volume: 3.5
            })
        );
        assert_eq!(b.take(), Updates::default()); // nothing new
        b.push(&tick(11_000, 101.0, 1.0));
        let u = b.take();
        assert_eq!(u.closed.len(), 1);
        assert_eq!(u.closed[0].close, 99.0);
        assert_eq!(u.forming.unwrap().time, 11);
    }

    #[test]
    fn fills_quiet_intervals_and_drops_late_ticks() {
        let mut b = BarBuilder::new(Interval::Seconds(1), Session::always(0), true);
        b.push(&tick(10_000, 100.0, 1.0));
        b.push(&tick(13_500, 105.0, 1.0)); // 11 and 12 had no trades
        let u = b.take();
        let times: Vec<i64> = u.closed.iter().map(|x| x.time).collect();
        assert_eq!(times, vec![10, 11, 12]);
        assert_eq!(u.closed[1].volume, 0.0);
        assert_eq!(u.closed[2].close, 100.0);
        b.push(&tick(12_900, 1.0, 1.0));
        assert_eq!(b.late, 1);
        assert_eq!(b.take(), Updates::default());
    }

    #[test]
    fn rejects_bad_ticks_and_ticks_outside_the_session() {
        let mut b = BarBuilder::new(Interval::Minutes(1), Session::nse(), false);
        // 2026-12-18 08:00 IST: before the open.
        let pre_open = (1_797_532_200 + 8 * 3600) * 1000;
        b.push(&tick(pre_open, 100.0, 1.0));
        b.push(&tick(pre_open + 3 * 3_600_000, f64::NAN, 1.0));
        b.push(&tick(pre_open + 3 * 3_600_000, -5.0, 1.0));
        assert_eq!(b.rejected, 3);
        assert!(b.take().is_empty());
    }

    #[test]
    fn seeded_history_bar_keeps_its_open_and_extremes() {
        let mut b = BarBuilder::new(Interval::Minutes(1), Session::always(0), false);
        b.seed(Bar {
            time: 60,
            open: 50.0,
            high: 55.0,
            low: 45.0,
            close: 52.0,
            volume: 10.0,
        });
        b.push(&tick(90_000, 56.0, 1.0));
        let f = b.take().forming.unwrap();
        assert_eq!(
            (f.open, f.high, f.low, f.close, f.volume),
            (50.0, 56.0, 45.0, 56.0, 11.0)
        );
    }

    #[test]
    fn a_million_ticks_stay_bounded() {
        // 200k ticks per second for 5 seconds, taken once per 60 Hz frame: memory stays
        // at one frame's worth of bars.
        let mut b = BarBuilder::new(Interval::Seconds(1), Session::always(0), true);
        let mut bars = 0;
        let t = 1_000_000_000i64;
        for i in 0..1_000_000u64 {
            let price = 100.0 + (i % 97) as f64 * 0.01;
            b.push(&tick(t + (i / 200) as i64, price, 0.1));
            if i % 3333 == 0 {
                let u = b.take();
                bars += u.closed.len();
                assert!(u.closed.len() <= 2);
            }
        }
        bars += b.take().closed.len();
        assert_eq!(bars, 4); // 5 seconds: four closed, one forming
    }
}
