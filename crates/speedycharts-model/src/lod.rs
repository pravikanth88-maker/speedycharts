//! Level-of-detail pyramid (docs/ARCHITECTURE.md 5.4).
//!
//! Level 0 is the series itself. Level `j` merges groups of `2^j` consecutive bars into
//! one OHLCV bar (first open, highest high, lowest low, last close, summed volume). When
//! zoomed out the engine draws the level whose groups are a few pixels wide, so the GPU
//! and the per-frame range queries see at most a few hundred bars per screen, however
//! long the series is.

use crate::Bars;

/// One merged level. Group `g` covers bars `[g * k, min((g + 1) * k, n))`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    /// Bars per group (a power of two).
    pub k: usize,
    pub open: Vec<f64>,
    pub high: Vec<f64>,
    pub low: Vec<f64>,
    pub close: Vec<f64>,
    pub volume: Vec<f64>,
}

impl Level {
    pub fn len(&self) -> usize {
        self.open.len()
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// Bar-index centre of group `g`, given the series length `n`.
    pub fn center(&self, g: usize, n: usize) -> f64 {
        let start = g * self.k;
        let end = ((g + 1) * self.k).min(n);
        (start + end - 1) as f64 * 0.5
    }

    fn from_columns(k: usize, o: &[f64], h: &[f64], l: &[f64], c: &[f64], v: &[f64]) -> Self {
        let groups = o.len().div_ceil(2);
        let mut out = Level {
            k,
            open: Vec::with_capacity(groups),
            high: Vec::with_capacity(groups),
            low: Vec::with_capacity(groups),
            close: Vec::with_capacity(groups),
            volume: Vec::with_capacity(groups),
        };
        out.rebuild_from(0, o, h, l, c, v);
        out
    }

    /// Recompute groups `g0..` from the level below (columns `o..v`).
    fn rebuild_from(&mut self, g0: usize, o: &[f64], h: &[f64], l: &[f64], c: &[f64], v: &[f64]) {
        let groups = o.len().div_ceil(2);
        let g0 = g0.min(self.len());
        for col in [
            &mut self.open,
            &mut self.high,
            &mut self.low,
            &mut self.close,
            &mut self.volume,
        ] {
            col.truncate(g0);
        }
        for g in g0..groups {
            let a = 2 * g;
            let b = (a + 1).min(o.len() - 1);
            self.open.push(o[a]);
            self.high.push(fmax(h[a], h[b]));
            self.low.push(fmin(l[a], l[b]));
            self.close.push(c[b]);
            self.volume.push(if a == b { v[a] } else { v[a] + v[b] });
        }
    }
}

/// max/min that skip NaN, so one bad print does not erase a whole group.
fn fmax(a: f64, b: f64) -> f64 {
    if a.is_nan() { b } else { a.max(b) }
}

fn fmin(a: f64, b: f64) -> f64 {
    if a.is_nan() { b } else { a.min(b) }
}

/// Merged levels 1.. of a series (level 0 is the series and is not copied).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pyramid {
    pub levels: Vec<Level>,
}

impl Pyramid {
    /// Build levels until a level has at most `min_groups` groups. About as much memory
    /// again as the series (n/2 + n/4 + …).
    pub fn build(bars: &Bars, min_groups: usize) -> Self {
        let mut levels: Vec<Level> = Vec::new();
        let mut len = bars.len();
        while len > min_groups.max(1) {
            let next = match levels.last() {
                None => Level::from_columns(
                    2,
                    &bars.open,
                    &bars.high,
                    &bars.low,
                    &bars.close,
                    &bars.volume,
                ),
                Some(p) => {
                    Level::from_columns(p.k * 2, &p.open, &p.high, &p.low, &p.close, &p.volume)
                }
            };
            len = next.len();
            levels.push(next);
        }
        Self { levels }
    }

    /// Level number (0 = raw bars) whose groups are at least `min_px` wide at `spacing`
    /// pixels per bar, or the coarsest level available.
    /// Bring the pyramid up to date after bars changed from index `from` onwards
    /// (edited, appended or removed). Only the affected groups of each level are
    /// recomputed: O(changed bars), not O(all bars).
    pub fn update_from(&mut self, bars: &Bars, from: usize, min_groups: usize) {
        let mut g = from;
        for j in 0..self.levels.len() {
            g /= 2;
            let (below, rest) = self.levels.split_at_mut(j);
            let level = &mut rest[0];
            match below.last() {
                None => level.rebuild_from(
                    g,
                    &bars.open,
                    &bars.high,
                    &bars.low,
                    &bars.close,
                    &bars.volume,
                ),
                Some(p) => level.rebuild_from(g, &p.open, &p.high, &p.low, &p.close, &p.volume),
            }
        }
        // Levels the series has outgrown or no longer needs.
        let top = |p: &Self| p.levels.last().map_or(bars.len(), Level::len);
        while top(self) > min_groups.max(1) {
            let next = match self.levels.last() {
                None => Level::from_columns(
                    2,
                    &bars.open,
                    &bars.high,
                    &bars.low,
                    &bars.close,
                    &bars.volume,
                ),
                Some(p) => {
                    Level::from_columns(p.k * 2, &p.open, &p.high, &p.low, &p.close, &p.volume)
                }
            };
            self.levels.push(next);
        }
        while self.levels.len() >= 2
            && self.levels[self.levels.len() - 2].len() <= min_groups.max(1)
        {
            self.levels.pop();
        }
    }

    pub fn level_for(&self, spacing: f64, min_px: f64) -> usize {
        let mut j = 0;
        let mut k = 1.0;
        while k * spacing < min_px && j < self.levels.len() {
            j += 1;
            k *= 2.0;
        }
        j
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(n: usize) -> Bars {
        let close: Vec<f64> = (0..n).map(|i| 100.0 + i as f64).collect();
        Bars::new(
            (0..n as i64).collect(),
            close.iter().map(|c| c - 0.5).collect(),
            close.iter().map(|c| c + 1.0).collect(),
            close.iter().map(|c| c - 1.0).collect(),
            close.clone(),
            vec![10.0; n],
        )
        .unwrap()
    }

    #[test]
    fn merges_groups_including_a_short_last_one() {
        let p = Pyramid::build(&bars(5), 1);
        let l1 = &p.levels[0];
        assert_eq!(l1.k, 2);
        assert_eq!(l1.len(), 3);
        assert_eq!(l1.open, vec![99.5, 101.5, 103.5]);
        assert_eq!(l1.close, vec![101.0, 103.0, 104.0]);
        assert_eq!(l1.high, vec![102.0, 104.0, 105.0]);
        assert_eq!(l1.low, vec![99.0, 101.0, 103.0]);
        assert_eq!(l1.volume, vec![20.0, 20.0, 10.0]);
        assert_eq!(l1.center(2, 5), 4.0);
        let l2 = &p.levels[1];
        assert_eq!(l2.k, 4);
        assert_eq!(l2.close, vec![103.0, 104.0]);
        assert_eq!(l2.volume, vec![40.0, 10.0]);
        assert_eq!(p.levels.last().unwrap().len(), 1);
    }

    /// Zoomed-out bars must show exactly the extremes of the bars they cover.
    #[test]
    fn every_level_matches_brute_force() {
        let b = crate::synthetic::daily(10_007, 500.0, 11);
        let p = Pyramid::build(&b, 1);
        for lv in &p.levels {
            for g in 0..lv.len() {
                let (s, e) = (g * lv.k, ((g + 1) * lv.k).min(b.len()));
                let hi = b.high[s..e].iter().copied().fold(f64::MIN, f64::max);
                let lo = b.low[s..e].iter().copied().fold(f64::MAX, f64::min);
                let vol: f64 = b.volume[s..e].iter().sum();
                assert_eq!(lv.high[g], hi, "k={} g={g}", lv.k);
                assert_eq!(lv.low[g], lo, "k={} g={g}", lv.k);
                assert_eq!(lv.open[g], b.open[s]);
                assert_eq!(lv.close[g], b.close[e - 1]);
                assert!((lv.volume[g] - vol).abs() <= vol * 1e-12);
            }
        }
    }

    #[test]
    fn picks_a_level_by_group_width() {
        let p = Pyramid::build(&bars(1 << 20), 256);
        assert_eq!(p.levels.len(), 12);
        assert_eq!(p.level_for(6.0, 2.5), 0);
        assert_eq!(p.level_for(1.0, 2.5), 2);
        assert_eq!(p.level_for(0.001, 2.5), 12);
    }

    #[test]
    fn incremental_update_matches_a_full_build() {
        let all = bars(5000);
        let mut part = all.clone();
        part.truncate(3000);
        let mut p = Pyramid::build(&part, 16);
        // Append in uneven steps, editing the last bar each time like a live feed.
        let mut n = 3000;
        for step in [1usize, 7, 64, 500, 1428] {
            let from = n - 1;
            n += step;
            let mut b = all.clone();
            b.truncate(n);
            b.close[n - 1] += 0.25; // forming bar, not final yet
            p.update_from(&b, from, 16);
            assert_eq!(p, Pyramid::build(&b, 16), "after {n} bars");
        }
        // Shrinking (a backfill that replaced the tail with fewer bars).
        let mut b = all.clone();
        b.truncate(40);
        p.update_from(&b, 30, 16);
        assert_eq!(p, Pyramid::build(&b, 16));
    }
}
