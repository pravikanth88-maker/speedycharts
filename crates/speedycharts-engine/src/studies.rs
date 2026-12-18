//! Indicators on the chart ("studies"): their values, GPU chunks per pyramid level,
//! and where they are drawn.

use crate::data::{CHUNK, Chunk};
use speedycharts_model::Bars;
use speedycharts_render::{Renderer, SERIES_GAP};
use speedycharts_ta as ta;
use std::ops::Range;

/// One indicator on the chart.
pub(crate) struct Study {
    pub id: u32,
    pub def: &'static ta::Def,
    /// Effective parameters (defaults filled in, clamped).
    pub params: Vec<f64>,
    /// CSS colour per output.
    pub colors: Vec<String>,
    /// GPU colour per output.
    pub gpu_colors: Vec<[f32; 4]>,
    /// Drawn over the price (else in its own pane).
    pub overlay: bool,
    /// Values per output, one per bar.
    pub columns: ta::Columns,
    /// GPU chunks: `chunks[output][level]`.
    pub chunks: Vec<Vec<Vec<Chunk>>>,
}

/// `#rrggbb` (or `#rrggbbaa`) to RGBA in 0..1.
pub(crate) fn parse_color(css: &str) -> Option<[f32; 4]> {
    let h = css.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    let a = if h.len() == 8 { byte(6)? } else { 255 };
    (h.len() == 6 || h.len() == 8)
        .then_some([byte(0)?, byte(2)?, byte(4)?, a])
        .map(|c| c.map(|v| v as f32 / 255.0))
}

impl Study {
    /// Build a study. `colors` override the defaults per output (invalid ones are
    /// ignored); `overlay` overrides the indicator's default placement.
    pub fn new(
        id: u32,
        kind: &str,
        params: &[f64],
        colors: &[String],
        overlay: Option<bool>,
    ) -> Result<Self, String> {
        let def = ta::def(kind).ok_or_else(|| format!("unknown indicator '{kind}'"))?;
        let params = def
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let v = params
                    .get(i)
                    .copied()
                    .filter(|v| v.is_finite())
                    .unwrap_or(p.default);
                let v = if p.integer { v.round() } else { v };
                v.clamp(p.min, p.max)
            })
            .collect();
        let colors: Vec<String> = def
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| {
                colors
                    .get(i)
                    .filter(|c| parse_color(c).is_some())
                    .cloned()
                    .unwrap_or_else(|| o.color.to_string())
            })
            .collect();
        let gpu_colors = colors
            .iter()
            .map(|c| parse_color(c).unwrap_or([0.5, 0.5, 0.5, 1.0]))
            .collect();
        Ok(Self {
            id,
            def,
            params,
            colors,
            gpu_colors,
            overlay: overlay.unwrap_or(def.overlay),
            columns: Vec::new(),
            chunks: Vec::new(),
        })
    }

    /// Short title, e.g. "EMA 20" or "MACD 12 26 9".
    pub fn title(&self) -> String {
        let mut t = self.def.name.to_string();
        for (v, p) in self.params.iter().zip(self.def.params) {
            t.push(' ');
            if p.integer {
                t.push_str(&format!("{v:.0}"));
            } else {
                t.push_str(&format!("{v}"));
            }
        }
        t
    }

    /// Recompute over `bars` and upload every level. `ks` is bars per group, per level.
    pub fn compute(&mut self, bars: &Bars, ks: &[usize], renderer: &mut Renderer) {
        self.release(renderer);
        let ind = ta::create(self.def.id, &self.params).expect("validated in new");
        self.columns = ta::batch(ind, bars);
        let n = bars.len();
        self.chunks = self
            .columns
            .iter()
            .map(|col| {
                ks.iter()
                    .map(|&k| upload_level(col, n, k, &mut |v| renderer.add_series_chunk(v)))
                    .collect()
            })
            .collect();
    }

    /// Free the GPU chunks.
    pub fn release(&mut self, renderer: &mut Renderer) {
        for c in self.chunks.drain(..).flatten().flatten() {
            renderer.remove_series_chunk(c.id);
        }
    }

    /// Range of output `o` over groups `[gf, gt)` of the level with `k` bars per group.
    pub fn range(&self, o: usize, k: usize, gf: usize, gt: usize) -> Option<(f64, f64)> {
        let col = &self.columns[o];
        let n = col.len();
        let groups = n.div_ceil(k);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for g in gf..gt.min(groups) {
            let v = sample(col, n, k, g);
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        (lo <= hi).then_some((lo, hi))
    }

    /// Range over every output, including zero for histograms.
    pub fn full_range(&self, k: usize, gf: usize, gt: usize) -> Option<(f64, f64)> {
        let mut r: Option<(f64, f64)> = None;
        for (o, out) in self.def.outputs.iter().enumerate() {
            let Some((lo, hi)) = self.range(o, k, gf, gt) else {
                continue;
            };
            let (lo, hi) = if out.plot == ta::Plot::Histogram {
                (lo.min(0.0), hi.max(0.0))
            } else {
                (lo, hi)
            };
            r = Some(match r {
                Some((a, b)) => (a.min(lo), b.max(hi)),
                None => (lo, hi),
            });
        }
        r
    }
}

/// Value drawn for group `g`: the value at the group's last bar, like a close.
fn sample(col: &[f64], n: usize, k: usize, g: usize) -> f64 {
    col[((g + 1) * k).min(n) - 1]
}

/// Chunks of one level of one output. Each chunk repeats the next chunk's first value
/// at its end, so lines continue across chunks.
fn upload_level(col: &[f64], n: usize, k: usize, add: &mut dyn FnMut(&[f32]) -> u32) -> Vec<Chunk> {
    let groups = n.div_ceil(k);
    let mut list = Vec::new();
    let mut values = Vec::with_capacity(CHUNK + 1);
    for first in (0..groups).step_by(CHUNK) {
        let end = (first + CHUNK).min(groups);
        let origin = (first..end)
            .rev()
            .map(|g| sample(col, n, k, g))
            .find(|v| v.is_finite())
            .unwrap_or(0.0);
        values.clear();
        values.extend((first..(end + 1).min(groups)).map(|g| {
            let v = sample(col, n, k, g);
            if v.is_finite() {
                (v - origin) as f32
            } else {
                SERIES_GAP
            }
        }));
        list.push(Chunk {
            id: add(&values),
            first,
            len: end - first,
            base: (first * k) as f64,
            origin,
        });
    }
    list
}

/// Split a draw's instance range so the forming bar's part is drawn separately (as
/// provisional). `last` is the index of the last instance of the whole level (the
/// segment or bar that includes the forming bar).
pub(crate) fn split_forming(instances: Range<u32>, last: u32) -> (Range<u32>, Option<Range<u32>>) {
    if instances.contains(&last) {
        (instances.start..last, Some(last..last + 1))
    } else {
        (instances, None)
    }
}

/// Text for an indicator value: compact for large numbers (volume-like).
pub(crate) fn value_text(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        "—".into()
    } else if v.abs() >= 1e5 {
        speedycharts_model::format::volume(v)
    } else {
        speedycharts_model::format::price(v, decimals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speedycharts_model::synthetic;

    #[test]
    fn colors_parse() {
        assert_eq!(parse_color("#ff0000"), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(
            parse_color("#00000080").map(|c| (c[3] * 255.0).round()),
            Some(128.0)
        );
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color("#12345"), None);
    }

    #[test]
    fn levels_sample_the_last_bar_and_chunks_overlap() {
        let bars = synthetic::daily(CHUNK + 50, 100.0, 4);
        let col: Vec<f64> = (0..bars.len()).map(|i| i as f64).collect();
        let mut uploads: Vec<Vec<f32>> = Vec::new();
        let mut add = |v: &[f32]| {
            uploads.push(v.to_vec());
            (uploads.len() - 1) as u32
        };
        let l0 = upload_level(&col, col.len(), 1, &mut add);
        let l2 = upload_level(&col, col.len(), 4, &mut add);
        assert_eq!(l0.len(), 2);
        assert_eq!(uploads[l0[0].id as usize].len(), CHUNK + 1);
        // Group g of level k = 4 shows bar 4g + 3; the partial last group shows the last bar.
        let c = &l2[0];
        let v = |g: usize| uploads[c.id as usize][g] as f64 + c.origin;
        assert_eq!(v(0), 3.0);
        assert_eq!(v(10), 43.0);
        let groups = col.len().div_ceil(4);
        assert_eq!(v(groups - 1), (col.len() - 1) as f64);
    }

    #[test]
    fn warmup_is_a_gap() {
        let col = vec![f64::NAN, f64::NAN, 5.0, 6.0];
        let mut uploads: Vec<Vec<f32>> = Vec::new();
        upload_level(&col, 4, 1, &mut |v| {
            uploads.push(v.to_vec());
            0
        });
        assert_eq!(uploads[0][0], SERIES_GAP);
        assert_eq!(uploads[0][3], 0.0); // origin is the last value
    }

    #[test]
    fn forming_split() {
        assert_eq!(split_forming(0..10, 9), (0..9, Some(9..10)));
        assert_eq!(split_forming(0..10, 12), (0..10, None));
        assert_eq!(split_forming(5..6, 5), (5..5, Some(5..6)));
    }

    #[test]
    fn titles() {
        let s = Study::new(1, "macd", &[], &[], None).unwrap();
        assert_eq!(s.title(), "MACD 12 26 9");
        assert!(!s.overlay);
        let b = Study::new(
            2,
            "bollinger",
            &[10.0, 2.5],
            &["#ff0000".into()],
            Some(false),
        )
        .unwrap();
        assert_eq!(b.title(), "Bollinger Bands 10 2.5");
        assert_eq!(b.colors[0], "#ff0000");
        assert!(!b.overlay);
    }
}
