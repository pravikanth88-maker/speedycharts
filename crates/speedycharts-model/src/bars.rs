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
    fn ranges() {
        let b = sample();
        assert_eq!(b.price_range(0, 3), Some((9.0, 15.0)));
        assert_eq!(b.price_range(1, 2), Some((10.0, 13.0)));
        assert_eq!(b.price_range(2, 2), None);
        assert_eq!(b.max_volume(0, 99), 300.0);
    }
}
