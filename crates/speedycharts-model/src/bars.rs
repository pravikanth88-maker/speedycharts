//! A bar series as struct-of-arrays columns (docs/ARCHITECTURE.md 5.3).

/// OHLCV bars in time order. `time` is seconds since the Unix epoch (UTC) of the bar's start.
#[derive(Clone, Debug, Default)]
pub struct Bars {
    pub time: Vec<i64>,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BarsError {
    LengthMismatch,
    NotSorted(usize),
}

impl std::fmt::Display for BarsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BarsError::LengthMismatch => write!(f, "bar columns have different lengths"),
            BarsError::NotSorted(i) => {
                write!(f, "bar times are not strictly increasing at index {i}")
            }
        }
    }
}

impl std::error::Error for BarsError {}

impl Bars {
    pub fn new(
        time: Vec<i64>,
        open: Vec<f64>,
        high: Vec<f64>,
        low: Vec<f64>,
        close: Vec<f64>,
        volume: Vec<f64>,
    ) -> Result<Self, BarsError> {
        let n = time.len();
        if [open.len(), high.len(), low.len(), close.len(), volume.len()]
            .iter()
            .any(|&l| l != n)
        {
            return Err(BarsError::LengthMismatch);
        }
        if let Some(i) = time.windows(2).position(|w| w[1] <= w[0]) {
            return Err(BarsError::NotSorted(i + 1));
        }
        Ok(Self {
            time,
            open,
            high,
            low,
            close,
            volume,
        })
    }

    pub fn len(&self) -> usize {
        self.time.len()
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty()
    }

    /// Lowest low and highest high over `[from, to)`, ignoring non-finite values.
    pub fn price_range(&self, from: usize, to: usize) -> Option<(f64, f64)> {
        let to = to.min(self.len());
        if from >= to {
            return None;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for i in from..to {
            if self.low[i].is_finite() {
                lo = lo.min(self.low[i]);
            }
            if self.high[i].is_finite() {
                hi = hi.max(self.high[i]);
            }
        }
        (lo <= hi).then_some((lo, hi))
    }

    /// Heikin-Ashi bars: smoothed candles where close is the bar's average price and
    /// open is the midpoint of the previous Heikin-Ashi bar's body. Times and volume
    /// are unchanged.
    pub fn heikin_ashi(&self) -> Bars {
        let n = self.len();
        let mut out = Bars {
            time: self.time.clone(),
            volume: self.volume.clone(),
            open: Vec::with_capacity(n),
            high: Vec::with_capacity(n),
            low: Vec::with_capacity(n),
            close: Vec::with_capacity(n),
        };
        let (mut po, mut pc) = (0.0, 0.0);
        for i in 0..n {
            let c = (self.open[i] + self.high[i] + self.low[i] + self.close[i]) * 0.25;
            let o = if i == 0 {
                (self.open[0] + self.close[0]) * 0.5
            } else {
                (po + pc) * 0.5
            };
            out.open.push(o);
            out.close.push(c);
            out.high.push(self.high[i].max(o).max(c));
            out.low.push(self.low[i].min(o).min(c));
            po = o;
            pc = c;
        }
        out
    }

    /// Recompute Heikin-Ashi bars `from..` into `ha` (which holds this series' HA
    /// bars, possibly stale from `from` on).
    pub fn heikin_ashi_update(&self, ha: &mut Bars, from: usize) {
        let from = from.min(ha.len());
        ha.truncate(from);
        let (mut po, mut pc) = if from > 0 {
            (ha.open[from - 1], ha.close[from - 1])
        } else {
            (0.0, 0.0)
        };
        for i in from..self.len() {
            let c = (self.open[i] + self.high[i] + self.low[i] + self.close[i]) * 0.25;
            let o = if i == 0 {
                (self.open[0] + self.close[0]) * 0.5
            } else {
                (po + pc) * 0.5
            };
            ha.time.push(self.time[i]);
            ha.volume.push(self.volume[i]);
            ha.open.push(o);
            ha.close.push(c);
            ha.high.push(self.high[i].max(o).max(c));
            ha.low.push(self.low[i].min(o).min(c));
            po = o;
            pc = c;
        }
    }

    /// Keep the first `len` bars.
    pub fn truncate(&mut self, len: usize) {
        self.time.truncate(len);
        for c in [
            &mut self.open,
            &mut self.high,
            &mut self.low,
            &mut self.close,
            &mut self.volume,
        ] {
            c.truncate(len);
        }
    }

    /// Append one bar (times must keep increasing; not checked here).
    pub fn push(&mut self, time: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) {
        self.time.push(time);
        self.open.push(open);
        self.high.push(high);
        self.low.push(low);
        self.close.push(close);
        self.volume.push(volume);
    }

    /// Merge `other` (sorted by time) into the end of the series: bars from
    /// `other.time[0]` up to its last time are replaced by `other`, and newer bars are
    /// kept (a backfill or repair in the middle leaves the forming bar alone). Returns
    /// the index of the first changed bar.
    pub fn splice_tail(&mut self, other: &Bars) -> usize {
        let (Some(&t0), Some(&t1)) = (other.time.first(), other.time.last()) else {
            return self.len();
        };
        let from = self.time.partition_point(|&t| t < t0);
        let after = self.time.partition_point(|&t| t <= t1);
        let keep = Bars {
            time: self.time.split_off(after),
            open: self.open.split_off(after),
            high: self.high.split_off(after),
            low: self.low.split_off(after),
            close: self.close.split_off(after),
            volume: self.volume.split_off(after),
        };
        self.truncate(from);
        for src in [other, &keep] {
            for i in 0..src.len() {
                self.push(
                    src.time[i],
                    src.open[i],
                    src.high[i],
                    src.low[i],
                    src.close[i],
                    src.volume[i],
                );
            }
        }
        from
    }

    /// Highest volume over `[from, to)`.
    pub fn max_volume(&self, from: usize, to: usize) -> f64 {
        let to = to.min(self.len());
        (from..to)
            .map(|i| self.volume[i])
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bars {
        Bars::new(
            vec![1, 2, 3],
            vec![10.0, 11.0, 12.0],
            vec![12.0, 13.0, 15.0],
            vec![9.0, 10.0, 11.0],
            vec![11.0, 12.0, 14.0],
            vec![100.0, 300.0, 200.0],
        )
        .unwrap()
    }

    #[test]
    fn rejects_bad_columns() {
        assert_eq!(
            Bars::new(vec![1, 2], vec![1.0], vec![], vec![], vec![], vec![]).unwrap_err(),
            BarsError::LengthMismatch
        );
        let one = vec![1.0, 1.0];
        assert_eq!(
            Bars::new(
                vec![2, 2],
                one.clone(),
                one.clone(),
                one.clone(),
                one.clone(),
                one
            )
            .unwrap_err(),
            BarsError::NotSorted(1)
        );
    }

    #[test]
    fn heikin_ashi_values() {
        let b = Bars::new(
            vec![1, 2],
            vec![10.0, 12.0],
            vec![14.0, 13.0],
            vec![9.0, 11.0],
            vec![12.0, 11.5],
            vec![1.0, 2.0],
        )
        .unwrap();
        let h = b.heikin_ashi();
        assert_eq!(h.open, vec![11.0, 11.125]);
        assert_eq!(h.close, vec![11.25, 11.875]);
        assert_eq!(h.high, vec![14.0, 13.0]);
        assert_eq!(h.low, vec![9.0, 11.0]);
        assert_eq!(h.volume, b.volume);
    }

    #[test]
    fn ranges() {
        let b = sample();
        assert_eq!(b.price_range(0, 3), Some((9.0, 15.0)));
        assert_eq!(b.price_range(1, 2), Some((10.0, 13.0)));
        assert_eq!(b.price_range(2, 2), None);
        assert_eq!(b.max_volume(0, 99), 300.0);
    }

    #[test]
    fn heikin_ashi_update_matches_full() {
        let b = crate::synthetic::daily(500, 100.0, 9);
        let mut ha = b.heikin_ashi();
        ha.close[450] = -1.0; // stale from 450 on
        b.heikin_ashi_update(&mut ha, 450);
        let full = b.heikin_ashi();
        assert_eq!(ha.open, full.open);
        assert_eq!(ha.close, full.close);
        assert_eq!(ha.time, full.time);
    }

    #[test]
    fn splice_replaces_overlap_and_appends() {
        let mut b = Bars::new(
            vec![1, 2, 3],
            vec![1.0; 3],
            vec![1.0; 3],
            vec![1.0; 3],
            vec![1.0; 3],
            vec![0.0; 3],
        )
        .unwrap();
        let tail = Bars::new(
            vec![3, 4],
            vec![2.0; 2],
            vec![2.0; 2],
            vec![2.0; 2],
            vec![2.0; 2],
            vec![0.0; 2],
        )
        .unwrap();
        assert_eq!(b.splice_tail(&tail), 2);
        assert_eq!(b.time, vec![1, 2, 3, 4]);
        assert_eq!(b.close, vec![1.0, 1.0, 2.0, 2.0]);
        // A repair in the middle keeps the newer bars.
        let mid = Bars::new(
            vec![2],
            vec![9.0],
            vec![9.0],
            vec![9.0],
            vec![9.0],
            vec![0.0],
        )
        .unwrap();
        assert_eq!(b.splice_tail(&mid), 1);
        assert_eq!(b.time, vec![1, 2, 3, 4]);
        assert_eq!(b.close, vec![1.0, 9.0, 2.0, 2.0]);
    }
}
