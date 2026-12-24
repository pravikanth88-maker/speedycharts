//! Indicators on the chart ("studies"): their values, GPU chunks per pyramid level,
//! and where they are drawn.

use crate::data::{Chunk, free_levels, sync_levels};
use speedycharts_model::Bars;
use speedycharts_render::{ChunkKind, ChunkSink, SERIES_GAP};
use speedycharts_ta as ta;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

/// What a study is computed from when that isn't the price: an output of an indicator.
#[derive(Clone, Debug, PartialEq)]
pub struct StudySource {
    /// An id from `speedycharts_ta::catalog`.
    pub kind: String,
    pub params: Vec<f64>,
    pub output: usize,
}

/// The scale of a study drawn over the price.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudyScale {
    /// The chart's.
    #[default]
    Price,
    /// The chart's, starting where the price starts when that is relative (percent, or
    /// indexed to 100): another symbol to compare with.
    Compare,
    /// Its own, filling the pane.
    Own,
}

/// What a study may have besides its kind, parameters and colours.
#[derive(Clone, Debug, Default)]
pub struct StudyOptions {
    /// Drawn over the price, or in its own pane; as the indicator says when None.
    pub overlay: Option<bool>,
    pub on: Option<StudySource>,
    /// The text of a `formula` (`speedycharts_ta::formula`).
    pub formula: Option<String>,
    pub scale: StudyScale,
}

/// Other symbols' bars, by the name formulas use.
pub(crate) type Symbols = HashMap<String, Arc<ta::formula::Other>>;

const LINES: [&str; ta::formula::MAX_OUTPUTS] = [
    "#2962ff", "#ff9800", "#ab47bc", "#26a69a", "#ef5350", "#fdd835", "#00bcd4", "#ec407a",
    "#8d6e63", "#7e57c2", "#9ccc65", "#787b86",
];

/// A formula as an indicator. Each text is kept once, as the catalogue's entries are.
fn formula_def(text: &str, p: &ta::formula::Program) -> &'static ta::Def {
    static KNOWN: LazyLock<Mutex<HashMap<String, &'static ta::Def>>> =
        LazyLock::new(Default::default);
    let mut known = KNOWN.lock().expect("no panic while held");
    if let Some(d) = known.get(text) {
        return d;
    }
    let keep = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
    let shown = |s: &str| {
        // A symbol alone needs no quotes to be read.
        let inner = s.trim_matches('"');
        keep(if inner.contains('"') { s } else { inner })
    };
    let outputs: Vec<ta::OutputDef> = p
        .names
        .iter()
        .zip(LINES)
        .map(|(n, color)| ta::OutputDef {
            name: shown(n),
            plot: ta::Plot::Line,
            color,
        })
        .collect();
    let d: &'static ta::Def = Box::leak(Box::new(ta::Def {
        id: "formula",
        name: shown(text),
        group: "Formulas",
        overlay: p.on_price,
        params: &[],
        outputs: Box::leak(outputs.into_boxed_slice()),
        levels: &[],
        range: None,
        formula: "",
    }));
    known.insert(text.to_string(), d);
    d
}

/// A study's formula, ready to run from the first bar, and the symbols it reads.
struct Compiled {
    start: ta::formula::Formula,
    symbols: Vec<String>,
}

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
    /// Computed from this indicator instead of the price, with its parameters filled in.
    pub on: Option<(&'static ta::Def, Vec<f64>, usize)>,
    pub scale: StudyScale,
    formula: Option<Compiled>,
    /// The study whose pane it is drawn in, when that is not its own.
    pub host: Option<u32>,
    /// The indicator fed bar by bar; holds the values per output, one per bar. None
    /// until computed.
    pub live: Option<ta::Live>,
    /// Values the engine supplies itself (order flow), instead of `live`.
    pub given: Option<Vec<Vec<f64>>>,
    /// Added to the title.
    pub note: &'static str,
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

fn titled(def: &ta::Def, params: &[f64]) -> String {
    let mut t = def.name.to_string();
    for (v, p) in params.iter().zip(def.params) {
        if p.integer {
            t.push_str(&format!(" {v:.0}"));
        } else {
            t.push_str(&format!(" {v}"));
        }
    }
    t
}

impl Study {
    /// Build a study. `colors` override the defaults per output (invalid ones are ignored).
    /// Symbols of a formula that `symbols` lacks are added to it, empty for now.
    pub fn new(
        id: u32,
        kind: &str,
        params: &[f64],
        colors: &[String],
        options: &StudyOptions,
        symbols: &mut Symbols,
    ) -> Result<Self, String> {
        let mut formula = None;
        let def = if kind == "formula" {
            let text = options.formula.as_deref().unwrap_or("").trim();
            let compile = || {
                ta::formula::compile(text, &[], &|s| symbols.get(s).cloned())
                    .map_err(|e| e.to_string())
            };
            let mut p = compile()?;
            if p.symbols.iter().any(|s| !symbols.contains_key(s)) {
                for s in &p.symbols {
                    symbols.entry(s.clone()).or_default();
                }
                p = ta::formula::compile(text, &[], &|s| symbols.get(s).cloned())
                    .map_err(|e| e.to_string())?;
            }
            let def = formula_def(text, &p);
            formula = Some(Compiled {
                start: p.formula,
                symbols: p.symbols,
            });
            def
        } else {
            ta::def(kind).ok_or_else(|| format!("unknown indicator '{kind}'"))?
        };
        let params = def.settings(params);
        let on = match options.on.as_ref().filter(|_| formula.is_none()) {
            Some(o) => {
                let d =
                    ta::def(&o.kind).ok_or_else(|| format!("unknown indicator '{}'", o.kind))?;
                let output = o.output.min(d.outputs.len() - 1);
                Some((d, d.settings(&o.params), output))
            }
            None => None,
        };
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
            // Values on another indicator's scale belong where that one is drawn.
            overlay: options
                .overlay
                .unwrap_or(def.overlay && on.as_ref().is_none_or(|o| o.0.overlay)),
            on,
            scale: options.scale,
            formula,
            host: None,
            live: None,
            given: None,
            note: "",
            chunks: Vec::new(),
        })
    }

    /// A pane whose values the engine supplies. `drawn`: with lines (else the engine
    /// draws it).
    pub fn given(id: u32, def: &'static ta::Def, note: &'static str, drawn: bool) -> Self {
        let colors: Vec<String> = def.outputs.iter().map(|o| o.color.to_string()).collect();
        let gpu_colors = colors
            .iter()
            .map(|c| parse_color(c).filter(|_| drawn).unwrap_or([0.0; 4]))
            .collect();
        Self {
            id,
            def,
            params: Vec::new(),
            colors,
            gpu_colors,
            overlay: false,
            on: None,
            scale: StudyScale::Price,
            formula: None,
            host: None,
            live: None,
            given: Some(vec![Vec::new(); def.outputs.len()]),
            note,
            chunks: Vec::new(),
        }
    }

    /// Short title, e.g. "EMA 20", "MACD 12 26 9" or "EMA 9 of RSI 14".
    pub fn title(&self) -> String {
        let mut t = titled(self.def, &self.params);
        if let Some((d, params, output)) = &self.on {
            t.push_str(&format!(" of {}", titled(d, params)));
            if d.outputs.len() > 1 {
                t.push_str(&format!(" {}", d.outputs[*output].name));
            }
        }
        t.push_str(self.note);
        t
    }

    /// The indicator whose fixed range and guide levels suit its pane.
    pub fn scale_def(&self) -> &'static ta::Def {
        match &self.on {
            // An average of an RSI reads on the RSI's scale; an RSI of anything on its own.
            Some((d, ..)) if self.def.overlay => d,
            _ => self.def,
        }
    }

    /// Whether this one's values are what `other` is computed from.
    pub fn feeds(&self, other: &Study) -> bool {
        other.scale_def().id == self.def.id
            && self.on.is_none()
            && matches!(&other.on, Some((d, p, _)) if d.id == self.def.id && *p == self.params)
    }

    /// Whether both are computed from the same thing.
    pub fn same_source(&self, other: &Study) -> bool {
        let key = |s: &Study| s.on.as_ref().map(|(d, p, o)| (d.id, p.clone(), *o));
        key(self) == key(other)
    }

    /// Whether it reads another symbol's bars.
    pub fn reads(&self, symbol: &str) -> bool {
        self.formula
            .as_ref()
            .is_some_and(|f| f.symbols.iter().any(|s| s == symbol))
    }

    fn indicator(&self) -> Box<dyn ta::Indicator> {
        if let Some(f) = &self.formula {
            return Box::new(f.start.clone());
        }
        let make = |d: &ta::Def, p: &[f64]| ta::create(d.id, p).expect("validated in new");
        let ind = make(self.def, &self.params);
        match &self.on {
            Some((d, p, output)) => Box::new(ta::indicators::On::new(make(d, p), *output, ind)),
            None => ind,
        }
    }

    /// Values per output, one per bar.
    pub fn columns(&self) -> &[Vec<f64>] {
        match &self.given {
            Some(g) => g,
            None => self.live.as_ref().map_or(&[], |l| l.columns().as_slice()),
        }
    }

    /// Recompute over `bars` and upload every level. `ks` is bars per group, per level.
    pub fn compute(&mut self, bars: &Bars, ks: &[usize], sink: &mut dyn ChunkSink) {
        self.release(sink);
        if self.given.is_some() {
            return; // the engine fills it
        }
        self.live = Some(ta::Live::with_history(self.indicator(), bars));
        self.sync_chunks(bars.len(), ks, 0, sink);
    }

    /// Bring values and chunks up to date after bars changed from index `from` on.
    /// The usual live cases (the forming bar changed, bars appended) cost a few
    /// indicator steps; anything reaching further back recomputes everything.
    pub fn update(&mut self, bars: &Bars, ks: &[usize], from: usize, sink: &mut dyn ChunkSink) {
        let n = bars.len();
        if self.given.is_some() {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return self.compute(bars, ks, sink);
        };
        let had = live.len();
        if had == 0 || from + 1 < had || n < had {
            return self.compute(bars, ks, sink);
        }
        if from < had {
            live.revise_last(&ta::Bar::of(bars, had - 1));
        }
        for i in had..n {
            live.push(&ta::Bar::of(bars, i));
        }
        self.sync_chunks(n, ks, from, sink);
    }

    pub fn sync_chunks(&mut self, n: usize, ks: &[usize], from: usize, sink: &mut dyn ChunkSink) {
        let levels: Vec<(usize, usize)> = ks.iter().map(|&k| (k, n.div_ceil(k))).collect();
        let outputs = self.def.outputs.len();
        self.chunks.resize_with(outputs, Vec::new);
        let columns: &[Vec<f64>] = match &self.given {
            Some(g) => g,
            None => self.live.as_ref().expect("computed").columns(),
        };
        for (o, chunks) in self.chunks.iter_mut().enumerate() {
            let col = &columns[o];
            sync_levels(
                chunks,
                &levels,
                from,
                true,
                ChunkKind::Series,
                sink,
                &mut |j, first, end| {
                    let k = levels[j].0;
                    (first..end)
                        .rev()
                        .map(|g| sample(col, n, k, g))
                        .find(|v| v.is_finite())
                        .unwrap_or(0.0)
                },
                &mut |j, g, _base, origin, out: &mut Vec<u8>| {
                    let v = sample(col, n, levels[j].0, g);
                    let f = if v.is_finite() {
                        (v - origin) as f32
                    } else {
                        SERIES_GAP
                    };
                    out.extend_from_slice(&f.to_ne_bytes());
                },
            );
        }
    }

    /// Free the GPU chunks.
    pub fn release(&mut self, sink: &mut dyn ChunkSink) {
        for mut c in self.chunks.drain(..) {
            free_levels(&mut c, ChunkKind::Series, sink);
        }
    }

    /// Range of output `o` over groups `[gf, gt)` of the level with `k` bars per group.
    pub fn range(&self, o: usize, k: usize, gf: usize, gt: usize) -> Option<(f64, f64)> {
        let col = &self.columns()[o];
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
    use crate::data::CHUNK;
    use speedycharts_model::synthetic;
    use speedycharts_render::MemorySink;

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

    fn values(sink: &MemorySink, chunks: &[Chunk]) -> Vec<f64> {
        chunks
            .iter()
            .flat_map(|c| {
                sink.read::<f32>(ChunkKind::Series, c.id)
                    .into_iter()
                    .take(c.len)
                    .map(move |v| {
                        if v > 1e38 {
                            f64::NAN
                        } else {
                            v as f64 + c.origin
                        }
                    })
            })
            .collect()
    }

    #[test]
    fn levels_sample_the_last_bar_and_chunks_overlap() {
        let bars = synthetic::daily(CHUNK + 50, 100.0, 4);
        let mut s = Study::new(
            1,
            "sma",
            &[1.0],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap(); // SMA 1 = close
        let mut sink = MemorySink::default();
        s.compute(&bars, &[1, 4], &mut sink);
        let l0 = &s.chunks[0][0];
        assert_eq!(l0.len(), 2);
        assert_eq!(
            sink.read::<f32>(ChunkKind::Series, l0[0].id).len(),
            CHUNK + 1
        );
        // Group g of level k = 4 shows bar 4g + 3; the partial last group shows the last bar.
        let v = values(&sink, &s.chunks[0][1]);
        assert!((v[0] - bars.close[3]).abs() < 1e-3);
        assert!((v[10] - bars.close[43]).abs() < 1e-3);
        assert!((v[v.len() - 1] - bars.close[bars.len() - 1]).abs() < 1e-3);
    }

    #[test]
    fn warmup_is_a_gap() {
        let bars = synthetic::daily(4, 100.0, 4);
        let mut s = Study::new(
            1,
            "sma",
            &[3.0],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap();
        let mut sink = MemorySink::default();
        s.compute(&bars, &[1], &mut sink);
        let raw = sink.read::<f32>(ChunkKind::Series, s.chunks[0][0][0].id);
        assert_eq!(raw[0], SERIES_GAP);
        assert_eq!(raw[3], 0.0); // origin is the last value
    }

    fn same_bits(a: &[Vec<f64>], b: &[Vec<f64>]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| {
                x.len() == y.len() && x.iter().zip(y).all(|(u, v)| u.to_bits() == v.to_bits())
            })
    }

    #[test]
    fn live_updates_match_a_full_compute() {
        let all = synthetic::intraday_minutes(CHUNK + 900, 100.0, 9);
        let ks = |n: usize| -> Vec<usize> {
            let mut v = vec![1];
            while n.div_ceil(*v.last().unwrap()) > 256 {
                v.push(v.last().unwrap() * 2);
            }
            v
        };
        let mut bars = all.clone();
        bars.truncate(CHUNK - 300);
        let mut s = Study::new(
            1,
            "macd",
            &[],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap();
        let mut sink = MemorySink::default();
        s.compute(&bars, &ks(bars.len()), &mut sink);
        let mut n = bars.len();
        while n < all.len() {
            let from = n - 1;
            n = (n + 1 + n % 23).min(all.len());
            bars = all.clone();
            bars.truncate(n);
            s.update(&bars, &ks(n), from, &mut sink);
        }
        let mut fresh = Study::new(
            1,
            "macd",
            &[],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap();
        let mut sink2 = MemorySink::default();
        fresh.compute(&bars, &ks(n), &mut sink2);
        assert!(same_bits(s.columns(), fresh.columns()));
        for o in 0..3 {
            for (a, b) in s.chunks[o].iter().zip(&fresh.chunks[o]) {
                let (x, y) = (values(&sink, a), values(&sink2, b));
                assert_eq!(x.len(), y.len());
                for (p, q) in x.iter().zip(&y) {
                    assert!(
                        (p.is_nan() && q.is_nan()) || (p - q).abs() < 1e-3,
                        "{p} vs {q}"
                    );
                }
            }
        }
        // A change far back recomputes everything.
        s.update(&bars, &ks(n), 10, &mut sink);
        assert!(same_bits(s.columns(), fresh.columns()));
    }

    #[test]
    fn forming_split() {
        assert_eq!(split_forming(0..10, 9), (0..9, Some(9..10)));
        assert_eq!(split_forming(0..10, 12), (0..10, None));
        assert_eq!(split_forming(5..6, 5), (5..5, Some(5..6)));
    }

    #[test]
    fn a_study_of_another_shares_its_pane() {
        let on = |kind: &str, params: Vec<f64>| StudySource {
            kind: kind.into(),
            params,
            output: 0,
        };
        let make = |kind, on: Option<&StudySource>| {
            let options = StudyOptions {
                on: on.cloned(),
                ..Default::default()
            };
            Study::new(1, kind, &[], &[], &options, &mut Symbols::new())
        };
        let new = |kind, on: Option<&StudySource>| make(kind, on).unwrap();
        let rsi = new("rsi", None);
        let avg = new("ema", Some(&on("rsi", vec![])));
        assert_eq!(avg.title(), "EMA 20 of RSI 14");
        assert!(!avg.overlay && rsi.feeds(&avg) && !avg.feeds(&rsi));
        assert_eq!(avg.scale_def().id, "rsi");
        // Another period is another indicator; an RSI of an EMA keeps its own scale.
        assert!(!rsi.feeds(&new("ema", Some(&on("rsi", vec![9.0])))));
        let of_ema = new("rsi", Some(&on("ema", vec![])));
        assert_eq!(of_ema.scale_def().id, "rsi");
        assert!(!new("ema", None).feeds(&of_ema));
        assert!(make("ema", Some(&on("nope", vec![]))).is_err());
    }

    #[test]
    fn a_formula_reads_other_symbols_as_they_change() {
        let bars = synthetic::intraday_minutes(600, 100.0, 9);
        let mut symbols = Symbols::new();
        let options = StudyOptions {
            formula: Some("close / TCS; \"NIFTY 50\"".into()),
            ..Default::default()
        };
        let mut s = Study::new(1, "formula", &[], &[], &options, &mut symbols).unwrap();
        assert!(s.reads("TCS") && s.reads("NIFTY 50") && !s.reads("INFY"));
        assert!(!s.overlay);
        assert_eq!(s.def.outputs[1].name, "NIFTY 50");
        let mut sink = MemorySink::default();
        s.compute(&bars, &[1], &mut sink);
        assert!(s.columns()[0].iter().all(|v| v.is_nan()));
        symbols["TCS"].set(bars.clone());
        s.compute(&bars, &[1], &mut sink);
        assert!(s.columns()[0].iter().all(|&v| v == 1.0));
        // The other symbol may come first, while the chart has no bars yet.
        let mut early = Study::new(2, "formula", &[], &[], &options, &mut symbols).unwrap();
        early.compute(&Bars::default(), &[1], &mut sink);
        early.compute(&bars, &[1], &mut sink);
        assert_eq!(early.columns()[0].len(), bars.len());
        // A tick of the other symbol changes only the newest value.
        let n = bars.len();
        let mut tail = Bars::default();
        tail.push(
            bars.time[n - 1],
            1.0,
            1.0,
            1.0,
            bars.close[n - 1] * 2.0,
            1.0,
        );
        symbols["TCS"].update(&tail);
        s.update(&bars, &[1], n - 1, &mut sink);
        assert_eq!((s.columns()[0][n - 1], s.columns()[0][n - 2]), (0.5, 1.0));
        let bad = StudyOptions {
            formula: Some("close +".into()),
            ..Default::default()
        };
        assert!(Study::new(1, "formula", &[], &[], &bad, &mut symbols).is_err());
    }

    #[test]
    fn titles() {
        let s = Study::new(
            1,
            "macd",
            &[],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap();
        assert_eq!(s.title(), "MACD 12 26 9");
        assert!(!s.overlay);
        let b = Study::new(
            2,
            "bollinger",
            &[10.0, 2.5],
            &["#ff0000".into()],
            &StudyOptions {
                overlay: Some(false),
                ..Default::default()
            },
            &mut Symbols::new(),
        )
        .unwrap();
        assert_eq!(b.title(), "Bollinger Bands 10 2.5");
        assert_eq!(b.colors[0], "#ff0000");
        assert!(!b.overlay);
    }
}

/// The streaming path end to end, without a GPU: trades → bars → pyramid → chunks and
/// indicators, as a live chart runs it frame by frame.
#[cfg(test)]
mod soak {
    use super::*;
    use crate::data::{LOD_MIN_GROUPS, Series};
    use speedycharts_feed::{BarBuilder, Interval, Session, Tick};
    use speedycharts_render::MemorySink;

    // One test per indicator, so they run side by side.
    #[test]
    fn eight_hours_of_ema() {
        soak("ema");
    }

    #[test]
    fn eight_hours_of_bollinger() {
        soak("bollinger");
    }

    #[test]
    fn eight_hours_of_rsi() {
        soak("rsi");
    }

    #[test]
    fn eight_hours_of_macd() {
        soak("macd");
    }

    #[test]
    fn eight_hours_of_supertrend() {
        soak("supertrend");
    }

    /// Eight hours of one-second bars keep memory proportional to the bars, and the
    /// indicator's values equal a fresh computation.
    fn soak(study: &str) {
        const HOURS: i64 = 8;
        const TRADES_PER_SEC: i64 = 20;
        let start_ms = 1_800_000_000_000i64;
        let mut series = Series::new(speedycharts_model::Bars::default());
        let mut builder = BarBuilder::new(Interval::Seconds(1), Session::always(0), true);
        let mut sink = MemorySink::default();
        let mut bar_chunks = Vec::new();
        let mut studies = [Study::new(
            0,
            study,
            &[],
            &[],
            &StudyOptions::default(),
            &mut Symbols::new(),
        )
        .unwrap()];
        let ks = |s: &Series| -> Vec<usize> { (0..s.levels()).map(|j| s.level(j).k).collect() };
        let mut price = 100.0f64;
        let mut seed = 1u64;
        let mut bytes_at_hour = Vec::new();
        // One "frame" per 1/60 s of simulated time.
        let frames = HOURS * 3600 * 60;
        for f in 0..frames {
            let t0 = start_ms + f * 1000 / 60;
            let n_trades = TRADES_PER_SEC / 60 + (f % 3 == 0) as i64;
            for i in 0..n_trades {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let r = (seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5;
                price = (price * (1.0 + r * 0.0004)).max(0.01);
                builder.push(&Tick {
                    time_ms: t0 + i,
                    price,
                    size: 1.0,
                });
            }
            let u = builder.take();
            if u.is_empty() {
                continue;
            }
            let mut tail = speedycharts_model::Bars::default();
            for b in u.closed.iter().chain(u.forming.iter()) {
                tail.push(b.time, b.open, b.high, b.low, b.close, b.volume);
            }
            let from = series.bars.splice_tail(&tail);
            series
                .pyramid
                .update_from(&series.bars, from, LOD_MIN_GROUPS);
            series.sync_bar_chunks(&mut bar_chunks, from, &mut sink);
            let k = ks(&series);
            for s in &mut studies {
                s.update(&series.bars, &k, from, &mut sink);
            }
            if (f + 1) % (3600 * 60) == 0 {
                let bytes: usize = sink.stores.iter().flatten().flatten().map(Vec::len).sum();
                bytes_at_hour.push((series.bars.len(), bytes));
            }
        }
        let n = series.bars.len();
        assert!((n as i64 - HOURS * 3600).abs() <= 1, "{n} bars");
        // No leaked chunks: every live chunk is referenced.
        let referenced = bar_chunks.iter().map(Vec::len).sum::<usize>();
        assert_eq!(sink.live(ChunkKind::Bars), referenced);
        let referenced: usize = studies
            .iter()
            .flat_map(|s| s.chunks.iter().flatten())
            .map(Vec::len)
            .sum();
        assert_eq!(sink.live(ChunkKind::Series), referenced);
        // Memory per bar stays flat from hour to hour (it grows with bars, not with time
        // or trades).
        let per_bar: Vec<f64> = bytes_at_hour
            .iter()
            .map(|&(b, m)| m as f64 / b as f64)
            .collect();
        let (lo, hi) = per_bar
            .iter()
            .fold((f64::MAX, 0.0f64), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(hi / lo < 1.25, "bytes per bar by hour: {per_bar:?}");
        // And the values equal a fresh computation over the final bars.
        for s in &studies {
            let mut fresh = Study::new(
                99,
                s.def.id,
                &[],
                &[],
                &StudyOptions::default(),
                &mut Symbols::new(),
            )
            .unwrap();
            fresh.compute(&series.bars, &ks(&series), &mut MemorySink::default());
            for (a, b) in s.columns().iter().zip(fresh.columns()) {
                assert!(
                    a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()),
                    "{}",
                    s.def.id
                );
            }
        }
    }
}
