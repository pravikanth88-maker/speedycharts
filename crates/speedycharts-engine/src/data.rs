//! Series data as the engine holds it: the bars, their level-of-detail pyramid, and
//! where each level lives on the GPU (docs/ARCHITECTURE.md 5.3, 5.4).

use speedycharts_model::{Bars, Pyramid};
use speedycharts_render::{BarInstance, LinePoint};

/// Bars (or points) per GPU chunk.
pub const CHUNK: usize = 1 << 16;
/// Stop building the pyramid once a level has this few groups.
pub const LOD_MIN_GROUPS: usize = 256;

/// One GPU chunk of one pyramid level.
#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    /// Index into the renderer's bar chunks or line chunks.
    pub id: u32,
    /// First group (of its level) in this chunk.
    pub first: usize,
    pub len: usize,
    /// Bar index subtracted from positions in this chunk.
    pub base: f64,
    /// Value subtracted from prices in this chunk.
    pub origin: f64,
}

/// Columns of one level: level 0 is the bars themselves.
pub struct LevelView<'a> {
    pub k: usize,
    pub open: &'a [f64],
    pub high: &'a [f64],
    pub low: &'a [f64],
    pub close: &'a [f64],
    pub volume: &'a [f64],
}

impl LevelView<'_> {
    pub fn len(&self) -> usize {
        self.open.len()
    }
}

/// A bar series with its pyramid.
#[derive(Default)]
pub struct Series {
    pub bars: Bars,
    pub pyramid: Pyramid,
}

impl Series {
    pub fn new(bars: Bars) -> Self {
        let pyramid = Pyramid::build(&bars, LOD_MIN_GROUPS);
        Self { bars, pyramid }
    }

    pub fn levels(&self) -> usize {
        1 + self.pyramid.levels.len()
    }

    pub fn level(&self, j: usize) -> LevelView<'_> {
        match j {
            0 => LevelView {
                k: 1,
                open: &self.bars.open,
                high: &self.bars.high,
                low: &self.bars.low,
                close: &self.bars.close,
                volume: &self.bars.volume,
            },
            j => {
                let l = &self.pyramid.levels[j - 1];
                LevelView {
                    k: l.k,
                    open: &l.open,
                    high: &l.high,
                    low: &l.low,
                    close: &l.close,
                    volume: &l.volume,
                }
            }
        }
    }

    /// Bar-index centre of group `g` at a level with `k` bars per group.
    pub fn center(&self, k: usize, g: usize) -> f64 {
        let start = g * k;
        let stop = ((g + 1) * k).min(self.bars.len());
        (start + stop - 1) as f64 * 0.5
    }

    /// Bar chunks for every level, appended to `uploads`.
    pub fn bar_chunks(&self, uploads: &mut Vec<Vec<BarInstance>>) -> Vec<Vec<Chunk>> {
        (0..self.levels())
            .map(|j| {
                let lv = self.level(j);
                let groups = lv.len();
                let mut list = Vec::new();
                for first in (0..groups).step_by(CHUNK) {
                    let end = (first + CHUNK).min(groups);
                    let base = (first * lv.k) as f64;
                    let origin = lv.close[end - 1];
                    uploads.push(
                        (first..end)
                            .map(|g| BarInstance {
                                index: (self.center(lv.k, g) - base) as f32,
                                open: (lv.open[g] - origin) as f32,
                                high: (lv.high[g] - origin) as f32,
                                low: (lv.low[g] - origin) as f32,
                                close: (lv.close[g] - origin) as f32,
                                volume: lv.volume[g] as f32,
                            })
                            .collect(),
                    );
                    list.push(Chunk {
                        id: (uploads.len() - 1) as u32,
                        first,
                        len: end - first,
                        base,
                        origin,
                    });
                }
                list
            })
            .collect()
    }

    /// Line chunks of the closes for every level, appended to `uploads`. Each chunk
    /// repeats the next chunk's first point, so the line continues across chunks.
    pub fn line_chunks(&self, uploads: &mut Vec<Vec<LinePoint>>) -> Vec<Vec<Chunk>> {
        (0..self.levels())
            .map(|j| {
                let lv = self.level(j);
                let groups = lv.len();
                let mut list = Vec::new();
                for first in (0..groups).step_by(CHUNK) {
                    let end = (first + CHUNK).min(groups);
                    let base = (first * lv.k) as f64;
                    let origin = lv.close[end - 1];
                    let last = (end + 1).min(groups);
                    uploads.push(
                        (first..last)
                            .map(|g| {
                                let v = lv.close[g];
                                LinePoint {
                                    index: (self.center(lv.k, g) - base) as f32,
                                    value: if v.is_finite() {
                                        (v - origin) as f32
                                    } else {
                                        0.0
                                    },
                                    valid: if v.is_finite() { 1.0 } else { 0.0 },
                                }
                            })
                            .collect(),
                    );
                    list.push(Chunk {
                        id: (uploads.len() - 1) as u32,
                        first,
                        len: end - first,
                        base,
                        origin,
                    });
                }
                list
            })
            .collect()
    }

    /// Value range and highest volume over groups `[gf, gt)` of level `j`. With
    /// `closes_only`, the range covers closes (for line charts) instead of highs and lows.
    pub fn range(
        &self,
        j: usize,
        gf: usize,
        gt: usize,
        closes_only: bool,
    ) -> (Option<(f64, f64)>, f64) {
        let lv = self.level(j);
        let gt = gt.min(lv.len());
        let (hi_col, lo_col) = if closes_only {
            (lv.close, lv.close)
        } else {
            (lv.high, lv.low)
        };
        let (mut lo, mut hi, mut vol) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        for g in gf.min(gt)..gt {
            if lo_col[g].is_finite() {
                lo = lo.min(lo_col[g]);
            }
            if hi_col[g].is_finite() {
                hi = hi.max(hi_col[g]);
            }
            if lv.volume[g].is_finite() {
                vol = vol.max(lv.volume[g]);
            }
        }
        ((lo <= hi).then_some((lo, hi)), vol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::synthetic;

    #[test]
    fn line_chunks_overlap_by_one_point() {
        let s = Series::new(synthetic::daily(CHUNK + 10, 100.0, 1));
        let mut up = Vec::new();
        let chunks = s.line_chunks(&mut up);
        let l0 = &chunks[0];
        assert_eq!(l0.len(), 2);
        assert_eq!(up[l0[0].id as usize].len(), CHUNK + 1);
        assert_eq!(up[l0[1].id as usize].len(), 10);
        // The repeated point is the same bar, expressed in the first chunk's frame.
        let p = up[l0[0].id as usize][CHUNK];
        assert_eq!(p.index as f64 + l0[0].base, CHUNK as f64);
        assert!(((p.value as f64 + l0[0].origin) - s.bars.close[CHUNK]).abs() < 1e-3);
    }

    #[test]
    fn closes_only_range() {
        let s = Series::new(synthetic::daily(100, 100.0, 2));
        let (r, _) = s.range(0, 0, 100, true);
        let (lo, hi) = r.unwrap();
        let c = &s.bars.close;
        assert_eq!(lo, c.iter().copied().fold(f64::MAX, f64::min));
        assert_eq!(hi, c.iter().copied().fold(f64::MIN, f64::max));
    }
}
