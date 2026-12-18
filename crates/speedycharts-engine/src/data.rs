//! Series data as the engine holds it: the bars, their level-of-detail pyramid, and
//! where each level lives on the GPU (docs/ARCHITECTURE.md 5.3, 5.4).

use speedycharts_model::{Bars, Pyramid};
use speedycharts_render::{BarInstance, ChunkKind, ChunkSink, LinePoint};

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

    /// Bring the bar chunks of every level up to date after bars changed from index
    /// `from` on (`from = 0` with empty `chunks` uploads everything).
    pub fn sync_bar_chunks(
        &self,
        chunks: &mut Vec<Vec<Chunk>>,
        from: usize,
        sink: &mut dyn ChunkSink,
    ) {
        let levels: Vec<(usize, usize)> = (0..self.levels())
            .map(|j| (self.level(j).k, self.level(j).len()))
            .collect();
        sync_levels(
            chunks,
            &levels,
            from,
            false,
            ChunkKind::Bars,
            sink,
            &mut |j, _first, end| self.level(j).close[end - 1],
            &mut |j, g, base, origin, out: &mut Vec<u8>| {
                let lv = self.level(j);
                let b = BarInstance {
                    index: (self.center(lv.k, g) - base) as f32,
                    open: (lv.open[g] - origin) as f32,
                    high: (lv.high[g] - origin) as f32,
                    low: (lv.low[g] - origin) as f32,
                    close: (lv.close[g] - origin) as f32,
                    volume: lv.volume[g] as f32,
                };
                out.extend_from_slice(bytemuck::bytes_of(&b));
            },
        );
    }

    /// Same for line chunks of the closes. Each chunk repeats the next chunk's first
    /// point, so the line continues across chunks.
    pub fn sync_line_chunks(
        &self,
        chunks: &mut Vec<Vec<Chunk>>,
        from: usize,
        sink: &mut dyn ChunkSink,
    ) {
        let levels: Vec<(usize, usize)> = (0..self.levels())
            .map(|j| (self.level(j).k, self.level(j).len()))
            .collect();
        sync_levels(
            chunks,
            &levels,
            from,
            true,
            ChunkKind::Lines,
            sink,
            &mut |j, _first, end| self.level(j).close[end - 1],
            &mut |j, g, base, origin, out: &mut Vec<u8>| {
                let lv = self.level(j);
                let v = lv.close[g];
                let p = LinePoint {
                    index: (self.center(lv.k, g) - base) as f32,
                    value: if v.is_finite() {
                        (v - origin) as f32
                    } else {
                        0.0
                    },
                    valid: if v.is_finite() { 1.0 } else { 0.0 },
                };
                out.extend_from_slice(bytemuck::bytes_of(&p));
            },
        );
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

/// Appends one element's bytes for (level, group, base, origin).
pub type PointFn<'a> = dyn FnMut(usize, usize, f64, f64, &mut Vec<u8>) + 'a;

/// Free every chunk in `chunks`.
pub fn free_levels(chunks: &mut Vec<Vec<Chunk>>, kind: ChunkKind, sink: &mut dyn ChunkSink) {
    for c in chunks.drain(..).flatten() {
        sink.free_chunk(kind, c.id);
    }
}

/// Bring chunked levels up to date after the data changed from bar `from` on.
///
/// `levels` gives (bars per group, groups) per level. Chunks hold `CHUNK` groups
/// each, aligned to multiples of `CHUNK`; with `overlap`, each also repeats the next
/// chunk's first group. Existing chunks keep their base and origin and are rewritten
/// from the first changed group only; new chunks take their origin from
/// `origin(level, first, end)`. `point(level, group, base, origin, out)` appends one
/// element's bytes. Per call the work is proportional to the changed groups (summed
/// over levels this is about twice the changed bars), not to the series.
#[allow(clippy::too_many_arguments)]
pub fn sync_levels(
    chunks: &mut Vec<Vec<Chunk>>,
    levels: &[(usize, usize)],
    from: usize,
    overlap: bool,
    kind: ChunkKind,
    sink: &mut dyn ChunkSink,
    origin: &mut dyn FnMut(usize, usize, usize) -> f64,
    point: &mut PointFn<'_>,
) {
    while chunks.len() > levels.len() {
        for c in chunks.pop().expect("non-empty") {
            sink.free_chunk(kind, c.id);
        }
    }
    chunks.resize_with(levels.len(), Vec::new);
    let mut bytes = Vec::new();
    for (j, (&(k, groups), list)) in levels.iter().zip(chunks.iter_mut()).enumerate() {
        // A level that is new to `chunks` is written whole.
        let g0 = if list.is_empty() {
            0
        } else {
            (from / k).min(groups)
        };
        let wanted = groups.div_ceil(CHUNK);
        while list.len() > wanted {
            let c = list.pop().expect("non-empty");
            sink.free_chunk(kind, c.id);
        }
        // With overlap, the chunk before the first changed one repeats its first group.
        let c_first = if overlap {
            g0.saturating_sub(1) / CHUNK
        } else {
            g0 / CHUNK
        };
        for ci in c_first..wanted {
            let first = ci * CHUNK;
            let end = (first + CHUNK).min(groups);
            let stop = if overlap { (end + 1).min(groups) } else { end };
            let existing = list.get(ci).copied();
            let start = match existing {
                Some(_) => g0.max(first).min(stop),
                None => first,
            };
            let (base, org) = match existing {
                Some(c) => (c.base, c.origin),
                None => ((first * k) as f64, origin(j, first, end)),
            };
            bytes.clear();
            for g in start..stop {
                point(j, g, base, org, &mut bytes);
            }
            let stride = if stop > start {
                bytes.len() / (stop - start)
            } else {
                0
            } as u32;
            let id = sink.write_chunk(
                kind,
                existing.map(|c| c.id),
                (start - first) as u32,
                &bytes,
                stride.max(1),
                (stop - first) as u32,
            );
            let chunk = Chunk {
                id,
                first,
                len: end - first,
                base,
                origin: org,
            };
            match list.get_mut(ci) {
                Some(c) => *c = chunk,
                None => list.push(chunk),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::synthetic;
    use speedycharts_render::MemorySink;

    #[test]
    fn line_chunks_overlap_by_one_point() {
        let s = Series::new(synthetic::daily(CHUNK + 10, 100.0, 1));
        let mut sink = MemorySink::default();
        let mut chunks = Vec::new();
        s.sync_line_chunks(&mut chunks, 0, &mut sink);
        let l0 = &chunks[0];
        assert_eq!(l0.len(), 2);
        let first: Vec<LinePoint> = sink.read(ChunkKind::Lines, l0[0].id);
        assert_eq!(first.len(), CHUNK + 1);
        assert_eq!(sink.read::<LinePoint>(ChunkKind::Lines, l0[1].id).len(), 10);
        // The repeated point is the same bar, expressed in the first chunk's frame.
        let p = first[CHUNK];
        assert_eq!(p.index as f64 + l0[0].base, CHUNK as f64);
        assert!(((p.value as f64 + l0[0].origin) - s.bars.close[CHUNK]).abs() < 1e-3);
    }

    /// Decode every level's bars in absolute terms, for comparing two chunk sets.
    fn decode_bars(sink: &MemorySink, chunks: &[Vec<Chunk>]) -> Vec<Vec<[f64; 6]>> {
        chunks
            .iter()
            .map(|list| {
                list.iter()
                    .flat_map(|c| {
                        sink.read::<BarInstance>(ChunkKind::Bars, c.id)
                            .into_iter()
                            .map(move |b| {
                                [
                                    b.index as f64 + c.base,
                                    b.open as f64 + c.origin,
                                    b.high as f64 + c.origin,
                                    b.low as f64 + c.origin,
                                    b.close as f64 + c.origin,
                                    b.volume as f64,
                                ]
                            })
                    })
                    .collect()
            })
            .collect()
    }

    fn decode_lines(sink: &MemorySink, chunks: &[Vec<Chunk>]) -> Vec<Vec<[f64; 2]>> {
        chunks
            .iter()
            .map(|list| {
                list.iter()
                    .flat_map(|c| {
                        sink.read::<LinePoint>(ChunkKind::Lines, c.id)
                            .into_iter()
                            .map(move |p| [p.index as f64 + c.base, p.value as f64 + c.origin])
                    })
                    .collect()
            })
            .collect()
    }

    fn close_enough(a: &[Vec<[f64; 6]>], b: &[Vec<[f64; 6]>]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| {
                x.len() == y.len()
                    && x.iter().zip(y).all(|(p, q)| {
                        p.iter()
                            .zip(q)
                            .all(|(u, v)| (u - v).abs() <= 1e-3 * v.abs().max(1.0))
                    })
            })
    }

    #[test]
    fn live_tail_sync_matches_a_full_upload() {
        // Grow a series past a chunk boundary bar by bar (with an edited forming bar
        // each time), syncing only the tail, then compare with a fresh upload.
        let all = synthetic::intraday_minutes(CHUNK + 3000, 100.0, 7);
        let mut bars = all.clone();
        bars.truncate(CHUNK - 500);
        let mut s = Series::new(bars.clone());
        let mut sink = MemorySink::default();
        let (mut bc, mut lc) = (Vec::new(), Vec::new());
        s.sync_bar_chunks(&mut bc, 0, &mut sink);
        s.sync_line_chunks(&mut lc, 0, &mut sink);
        let mut n = bars.len();
        while n < all.len() {
            let from = n - 1;
            n = (n + 1 + n % 37).min(all.len());
            let mut b = all.clone();
            b.truncate(n);
            b.close[n - 1] = b.open[n - 1]; // forming: not the final close yet
            s.bars = b;
            s.pyramid.update_from(&s.bars, from, LOD_MIN_GROUPS);
            s.sync_bar_chunks(&mut bc, from, &mut sink);
            s.sync_line_chunks(&mut lc, from, &mut sink);
        }
        let fresh = Series::new(s.bars.clone());
        let mut sink2 = MemorySink::default();
        let (mut bc2, mut lc2) = (Vec::new(), Vec::new());
        fresh.sync_bar_chunks(&mut bc2, 0, &mut sink2);
        fresh.sync_line_chunks(&mut lc2, 0, &mut sink2);
        assert!(close_enough(
            &decode_bars(&sink, &bc),
            &decode_bars(&sink2, &bc2)
        ));
        let (l1, l2) = (decode_lines(&sink, &lc), decode_lines(&sink2, &lc2));
        assert_eq!(l1.len(), l2.len());
        for (x, y) in l1.iter().zip(&l2) {
            assert_eq!(x.len(), y.len());
            for (p, q) in x.iter().zip(y) {
                assert!((p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3);
            }
        }
        // Nothing leaked: one live chunk per (level, chunk).
        assert_eq!(
            sink.live(ChunkKind::Bars),
            bc.iter().map(Vec::len).sum::<usize>()
        );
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
