//! Building blocks shared by the indicators. Every one of them skips NaN inputs, so
//! indicators chain naturally: a signal line starts at the first valid value of its
//! source.

use std::collections::VecDeque;

/// The last `p` values, with a running sum that is recomputed from the window every
/// `p` pushes, so rounding error never builds up over long histories.
#[derive(Clone, Debug)]
pub struct Window {
    buf: Vec<f64>,
    pos: usize,
    len: usize,
    sum: f64,
}

impl Window {
    pub fn new(p: usize) -> Self {
        Self {
            buf: vec![0.0; p.max(1)],
            pos: 0,
            len: 0,
            sum: 0.0,
        }
    }

    pub fn period(&self) -> usize {
        self.buf.len()
    }

    pub fn full(&self) -> bool {
        self.len == self.buf.len()
    }

    /// Add a value; returns the value that fell out of the window, if any.
    pub fn push(&mut self, x: f64) -> Option<f64> {
        let p = self.buf.len();
        let out = self.full().then(|| self.buf[self.pos]);
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % p;
        self.len = (self.len + 1).min(p);
        if self.pos == 0 {
            self.sum = self.buf.iter().sum();
        } else {
            self.sum += x - out.unwrap_or(0.0);
        }
        out
    }

    pub fn sum(&self) -> f64 {
        self.sum
    }

    pub fn mean(&self) -> f64 {
        if self.full() {
            self.sum / self.buf.len() as f64
        } else {
            f64::NAN
        }
    }

    /// Values from oldest to newest.
    pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
        let start = if self.full() { self.pos } else { 0 };
        (0..self.len).map(move |i| self.buf[(start + i) % self.buf.len()])
    }
}

/// Simple moving average.
#[derive(Clone, Debug)]
pub struct Sma(Window);

impl Sma {
    pub fn new(p: usize) -> Self {
        Self(Window::new(p))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        self.0.push(x);
        self.0.mean()
    }
}

/// Exponential smoothing seeded with the simple mean of the first `p` values.
/// `alpha = 2 / (p + 1)` gives the EMA, `alpha = 1 / p` gives Wilder's RMA.
#[derive(Clone, Debug)]
pub struct Smooth {
    p: usize,
    alpha: f64,
    count: usize,
    value: f64,
}

impl Smooth {
    pub fn ema(p: usize) -> Self {
        let p = p.max(1);
        Self {
            p,
            alpha: 2.0 / (p as f64 + 1.0),
            count: 0,
            value: 0.0,
        }
    }

    pub fn wilder(p: usize) -> Self {
        let p = p.max(1);
        Self {
            p,
            alpha: 1.0 / p as f64,
            count: 0,
            value: 0.0,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        self.count += 1;
        if self.count < self.p {
            self.value += x;
            return f64::NAN;
        }
        if self.count == self.p {
            self.value = (self.value + x) / self.p as f64;
        } else {
            self.value += self.alpha * (x - self.value);
        }
        self.value
    }
}

/// Linearly weighted moving average (weights 1..=p, newest heaviest).
#[derive(Clone, Debug)]
pub struct Wma {
    w: Window,
    numerator: f64,
    since_resync: usize,
}

impl Wma {
    pub fn new(p: usize) -> Self {
        Self {
            w: Window::new(p),
            numerator: 0.0,
            since_resync: 0,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        let p = self.w.period() as f64;
        let sum_before = self.w.sum();
        let was_full = self.w.full();
        self.w.push(x);
        self.since_resync += 1;
        if self.since_resync >= self.w.period() || !was_full {
            // Recompute exactly while filling and once per period after that.
            self.since_resync = 0;
            self.numerator = self
                .w
                .iter()
                .enumerate()
                .map(|(i, v)| (i + 1) as f64 * v)
                .sum();
        } else {
            // Every old value loses one weight; the new value gets weight p.
            self.numerator += p * x - sum_before;
        }
        if self.w.full() {
            self.numerator / (p * (p + 1.0) / 2.0)
        } else {
            f64::NAN
        }
    }
}

/// Highest and lowest of the last `p` values, O(1) amortised (monotonic queues).
#[derive(Clone, Debug)]
pub struct Extremes {
    p: usize,
    count: usize,
    max: VecDeque<(usize, f64)>,
    min: VecDeque<(usize, f64)>,
}

impl Extremes {
    pub fn new(p: usize) -> Self {
        Self {
            p: p.max(1),
            count: 0,
            max: VecDeque::new(),
            min: VecDeque::new(),
        }
    }

    /// Push a high and a low; returns (highest, lowest) once `p` values are in.
    pub fn next(&mut self, high: f64, low: f64) -> (f64, f64) {
        let i = self.count;
        self.count += 1;
        while self.max.back().is_some_and(|&(_, v)| v <= high) {
            self.max.pop_back();
        }
        self.max.push_back((i, high));
        while self.min.back().is_some_and(|&(_, v)| v >= low) {
            self.min.pop_back();
        }
        self.min.push_back((i, low));
        let oldest = (i + 1).saturating_sub(self.p);
        while self.max.front().is_some_and(|&(j, _)| j < oldest) {
            self.max.pop_front();
        }
        while self.min.front().is_some_and(|&(j, _)| j < oldest) {
            self.min.pop_front();
        }
        if self.count < self.p {
            return (f64::NAN, f64::NAN);
        }
        (self.max[0].1, self.min[0].1)
    }
}

/// Average true range (Wilder). The first bar has no previous close and is skipped,
/// so the first value is at bar `p`.
#[derive(Clone, Debug)]
pub struct Atr {
    prev_close: f64,
    rma: Smooth,
}

impl Atr {
    pub fn new(p: usize) -> Self {
        Self {
            prev_close: f64::NAN,
            rma: Smooth::wilder(p),
        }
    }

    pub fn next(&mut self, high: f64, low: f64, close: f64) -> f64 {
        let tr = true_range(high, low, self.prev_close);
        self.prev_close = close;
        self.rma.next(tr)
    }
}

/// True range; NaN without a previous close.
pub fn true_range(high: f64, low: f64, prev_close: f64) -> f64 {
    if prev_close.is_nan() {
        return f64::NAN;
    }
    (high - low)
        .max((high - prev_close).abs())
        .max((low - prev_close).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_sum_stays_exact() {
        let mut w = Window::new(3);
        for x in [1.0, 2.0, 3.0, 4.0, 5.0] {
            w.push(x);
        }
        assert_eq!(w.sum(), 12.0);
        assert_eq!(w.iter().collect::<Vec<_>>(), vec![3.0, 4.0, 5.0]);
    }

    #[test]
    fn ema_seeds_with_sma() {
        let mut e = Smooth::ema(3);
        assert!(e.next(1.0).is_nan());
        assert!(e.next(2.0).is_nan());
        assert_eq!(e.next(3.0), 2.0);
        assert_eq!(e.next(6.0), 4.0);
    }

    #[test]
    fn extremes_slide() {
        let mut x = Extremes::new(2);
        assert!(x.next(5.0, 1.0).0.is_nan());
        assert_eq!(x.next(3.0, 2.0), (5.0, 1.0));
        assert_eq!(x.next(4.0, 3.0), (4.0, 2.0));
    }
}
