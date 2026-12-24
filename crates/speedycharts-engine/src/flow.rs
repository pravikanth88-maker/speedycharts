//! Order flow on the chart (docs/ARCHITECTURE.md section 18.4): footprints, delta and
//! cumulative delta, big trades, resting size over time and the traded profile by side.

use crate::profiles::ProfileFrame;
use crate::{Align, Label};
use serde::{Deserialize, Serialize};
use speedycharts_model::flow::{
    Depth, Estimator, FlowBars, FlowRule, Footprint, Resting, Snapshot, Trade, base_row, orders,
    row_of,
};
use speedycharts_model::{Bars, format};
use speedycharts_render::{Rect, Segment};
use speedycharts_ta::{Def, OutputDef, Plot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FootprintMode {
    #[default]
    Off,
    /// Sells × buys.
    Pair,
    Delta,
    Total,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CvdMode {
    #[default]
    Off,
    Line,
    Candles,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowProfile {
    #[default]
    Off,
    /// Sells and buys side by side.
    Split,
    Delta,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FlowConfig {
    pub footprint: FootprintMode,
    /// Row height in price units; 0: as fine as can be read.
    pub row: f64,
    /// Diagonal ratio that counts as an imbalance.
    pub ratio: f64,
    /// Imbalances in a row that count as stacked.
    pub stack: usize,
    pub cvd: CvdMode,
    /// Start the cumulative delta afresh each session.
    pub cvd_reset: bool,
    pub delta: bool,
    pub spread: bool,
    /// Mark orders of at least this size; 0: off, below 0: the largest 0.2%.
    pub big: f64,
    pub heatmap: bool,
    pub profile: FlowProfile,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            footprint: FootprintMode::Off,
            row: 0.0,
            ratio: 3.0,
            stack: 3,
            cvd: CvdMode::Off,
            cvd_reset: true,
            delta: false,
            spread: false,
            big: 0.0,
            heatmap: false,
            profile: FlowProfile::Off,
        }
    }
}

impl FlowConfig {
    fn on(&self) -> bool {
        *self
            != Self {
                row: self.row,
                ratio: self.ratio,
                stack: self.stack,
                cvd_reset: self.cvd_reset,
                ..Self::default()
            }
    }
}

const fn def(id: &'static str, name: &'static str, outputs: &'static [OutputDef]) -> Def {
    Def {
        id,
        name,
        group: "Order flow",
        overlay: false,
        params: &[],
        outputs,
        levels: &[0.0],
        range: None,
        formula: "",
    }
}

const fn out(name: &'static str, plot: Plot, color: &'static str) -> OutputDef {
    OutputDef { name, plot, color }
}

pub(crate) static CVD: Def = def(
    "cvd",
    "Cumulative delta",
    &[out("CVD", Plot::Line, "#2962ff")],
);
pub(crate) static CVD_CANDLES: Def = def(
    "cvd-candles",
    "Cumulative delta",
    &[
        out("Open", Plot::Line, "#787b86"),
        out("High", Plot::Line, "#26a69a"),
        out("Low", Plot::Line, "#ef5350"),
        out("Close", Plot::Line, "#2962ff"),
    ],
);
pub(crate) static DELTA: Def = def(
    "delta",
    "Delta",
    &[out("Delta", Plot::Histogram, "#26a69a")],
);
pub(crate) static SPREAD: Def = def(
    "spread",
    "Bid-ask spread",
    &[out("Spread", Plot::Line, "#f5a623")],
);

/// Study ids of the panes above; the host's own ids are small.
pub(crate) const CVD_ID: u32 = u32::MAX - 1;
pub(crate) const DELTA_ID: u32 = u32::MAX - 2;
pub(crate) const SPREAD_ID: u32 = u32::MAX - 3;

/// Trades kept (32 bytes each); footprints outlive them.
const MAX_TRADES: usize = 2_000_000;
/// Bars of resting size kept.
const MAX_RESTING: usize = 5_000;
/// Rows of resting size kept away from the middle, per side.
const RESTING_ROWS: i64 = 1_500;
/// Numbers drawn in one frame.
const MAX_NUMBERS: usize = 2_500;

const SELL: [f32; 4] = [0.94, 0.33, 0.31, 1.0];
const BUY: [f32; 4] = [0.15, 0.65, 0.6, 1.0];
const POC: [f32; 4] = [0.96, 0.65, 0.14, 0.95];

fn fade(c: [f32; 4], a: f64) -> [f32; 4] {
    [c[0], c[1], c[2], a as f32]
}

/// Something per bar, by the bar's time.
#[derive(Clone, Debug, Default)]
struct ByBar<T> {
    time: Vec<i64>,
    item: Vec<T>,
}

impl<T: Default> ByBar<T> {
    fn at(&mut self, time: i64) -> &mut T {
        let i = self.time.partition_point(|&t| t < time);
        if self.time.get(i) != Some(&time) {
            self.time.insert(i, time);
            self.item.insert(i, T::default());
        }
        &mut self.item[i]
    }

    fn get(&self, time: i64) -> Option<&T> {
        self.time.binary_search(&time).ok().map(|i| &self.item[i])
    }

    /// The items of bars with these times.
    fn range(&self, from: i64, to: i64) -> impl Iterator<Item = (i64, &T)> {
        let a = self.time.partition_point(|&t| t < from);
        let b = self.time.partition_point(|&t| t <= to);
        (a..b.max(a)).map(|i| (self.time[i], &self.item[i]))
    }
}

#[derive(Default)]
pub(crate) struct Flow {
    pub config: FlowConfig,
    /// Classified from snapshots, not the exchange's own flag.
    pub estimated: bool,
    /// Book levels per side the source sends.
    levels: usize,
    /// Base row height; 0 until there is a trade.
    row: f64,
    trades: Vec<Trade>,
    /// Trades already counted into the prints.
    counted: usize,
    prints: ByBar<Footprint>,
    resting: ByBar<Resting>,
    depths: Vec<Depth>,
    /// Spans without recording, ms.
    pub gaps: Vec<(i64, i64)>,
    estimator: Estimator,
    /// Bars made from the trades themselves.
    rule: Option<FlowBars>,
    big: Vec<Trade>,
    big_at: f64,
    big_of: usize,
    /// First bar whose values changed since the panes were filled.
    pub dirty: Option<usize>,
}

/// Totals and a size histogram for the host's panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowStats {
    pub estimated: bool,
    pub trades: usize,
    pub buys: f64,
    pub sells: f64,
    /// Orders by size: lower edge, then how many were buys and sells.
    pub sizes: Vec<(f64, u32, u32)>,
    pub from_ms: i64,
    pub to_ms: i64,
}

impl Flow {
    pub fn wanted(&self) -> bool {
        self.config.on() || self.rule.is_some()
    }

    /// Another series: everything goes but the settings.
    pub fn reset(&mut self) {
        *self = Flow {
            config: std::mem::take(&mut self.config),
            ..Default::default()
        };
    }

    pub fn set_config(&mut self, mut c: FlowConfig) {
        c.ratio = if c.ratio.is_finite() {
            c.ratio.clamp(1.1, 100.0)
        } else {
            3.0
        };
        c.stack = c.stack.clamp(2, 50);
        if !c.row.is_finite() || c.row < 0.0 {
            c.row = 0.0;
        }
        if c.big != self.config.big {
            self.big_of = 0;
        }
        self.config = c;
        self.dirty = Some(0);
    }

    pub fn set_rule(&mut self, rule: Option<FlowRule>) {
        self.rule = rule.map(FlowBars::new);
    }

    pub fn push(&mut self, trades: impl IntoIterator<Item = Trade>) {
        if !self.wanted() {
            return;
        }
        let end = self.trades.last().map_or(i64::MIN, |t| t.time_ms);
        let start = self.trades.len();
        self.trades.extend(trades.into_iter().filter(Trade::valid));
        let ordered = self.trades[start..]
            .iter()
            .try_fold(end, |p, t| (t.time_ms >= p).then_some(t.time_ms))
            .is_some();
        if !ordered {
            // Older trades arrived (a backfill): count everything again.
            self.trades.sort_by_key(|t| t.time_ms);
            self.recount();
        }
    }

    pub fn push_snapshot(&mut self, s: Snapshot) {
        if self.wanted() {
            self.estimated = true;
            if let Some(t) = self.estimator.push(s) {
                self.push([t]);
            }
        }
    }

    /// The stream broke off: what trades until it is back is not known.
    pub fn break_off(&mut self) {
        self.estimator.reset();
    }

    pub fn push_depth(&mut self, d: Depth) {
        if self.config.heatmap || self.config.spread {
            self.levels = self.levels.max(d.bids.len()).max(d.asks.len());
            self.depths.push(d);
        }
    }

    /// The bars changed from index `from` on (new ones, or a backfill between).
    pub fn bars_changed(&mut self, from: usize) {
        self.dirty = Some(self.dirty.map_or(from, |d| d.min(from)));
    }

    fn recount(&mut self) {
        self.counted = 0;
        self.prints = ByBar::default();
        if let Some(b) = self.rule.take() {
            self.rule = Some(b.restarted());
        }
        self.dirty = Some(0);
    }

    /// In rule mode: the bars to replace the chart's from the first new one on.
    pub fn build_bars(&mut self) -> Option<Bars> {
        let rule = self.rule.as_mut()?;
        let from = self.counted;
        if from == self.trades.len() {
            return None;
        }
        if self.row == 0.0 {
            self.row = base_row(self.trades[0].price, self.trades.iter().map(|t| t.price));
        }
        let mut first = None;
        for t in &self.trades[from..] {
            if let Some(i) = rule.push(t) {
                first.get_or_insert(i);
                let time = rule.bars.time[i];
                self.prints.at(time).add(t, self.row);
            }
        }
        self.counted = self.trades.len();
        let mut tail = Bars::default();
        let b = &rule.bars;
        for i in first?..b.len() {
            tail.push(
                b.time[i],
                b.open[i],
                b.high[i],
                b.low[i],
                b.close[i],
                b.volume[i],
            );
        }
        Some(tail)
    }

    /// Count new trades and book snapshots into the chart's bars.
    pub fn apply(&mut self, bars: &Bars) {
        let bar_of = |ms: i64| {
            let i = bars.time.partition_point(|&t| t <= ms.div_euclid(1000));
            i.checked_sub(1)
        };
        if self.rule.is_none() && self.counted < self.trades.len() && !bars.is_empty() {
            if self.row == 0.0 {
                self.row = base_row(self.trades[0].price, self.trades.iter().map(|t| t.price));
            }
            let mut from = usize::MAX;
            // Neighbouring trades share a bar: look it up only when it ends.
            let (mut bar, mut until) = (None, i64::MIN);
            for t in &self.trades[self.counted..] {
                if t.time_ms >= until || bar.is_none() {
                    bar = bar_of(t.time_ms);
                    until = bar
                        .and_then(|i| bars.time.get(i + 1))
                        .map_or(i64::MAX, |t| t * 1000);
                }
                if let Some(i) = bar {
                    self.prints.at(bars.time[i]).add(t, self.row);
                    from = from.min(i);
                }
            }
            self.counted = self.trades.len();
            if from != usize::MAX {
                self.bars_changed(from);
            }
        }
        if self.trades.len() > MAX_TRADES && self.rule.is_none() {
            let drop = MAX_TRADES / 4;
            self.trades.drain(..drop);
            self.counted -= drop.min(self.counted);
            self.big_of = 0;
        }
        if !self.depths.is_empty() && !bars.is_empty() {
            let mut from = usize::MAX;
            for d in std::mem::take(&mut self.depths) {
                let (Some(i), Some(best)) = (bar_of(d.time_ms), d.bids.first().or(d.asks.first()))
                else {
                    continue;
                };
                if self.row == 0.0 {
                    let prices = d.bids.iter().chain(&d.asks).map(|l| l.0);
                    self.row = base_row(best.0, prices);
                }
                let mid = row_of(best.0, self.row);
                let r = self.resting.at(bars.time[i]);
                for &(p, q) in d.bids.iter().chain(&d.asks) {
                    if (row_of(p, self.row) - mid).abs() <= RESTING_ROWS {
                        r.sum.add_at(p, q, self.row);
                    }
                }
                r.snapshots += 1;
                r.spread = d.spread().unwrap_or(f64::NAN);
                from = from.min(i);
            }
            let extra = self.resting.time.len().saturating_sub(MAX_RESTING);
            self.resting.time.drain(..extra);
            self.resting.item.drain(..extra);
            if from != usize::MAX {
                self.bars_changed(from);
            }
        }
    }

    /// Bring one pane's values up to date from bar `from` on.
    pub fn fill(&self, id: u32, cols: &mut Vec<Vec<f64>>, bars: &Bars, offset: i64, from: usize) {
        let outputs = if id == CVD_ID && self.config.cvd == CvdMode::Candles {
            4
        } else {
            1
        };
        let n = bars.len();
        cols.resize_with(outputs, Vec::new);
        let from = cols
            .iter()
            .map(Vec::len)
            .min()
            .unwrap_or(0)
            .min(from)
            .min(n);
        for c in cols.iter_mut() {
            c.truncate(from);
            c.reserve(n - from);
        }
        let day = |i: usize| (bars.time[i] + offset).div_euclid(86_400);
        // Bars before the first trade have nothing to show.
        let first = match id {
            SPREAD_ID => self.resting.time.first(),
            _ => self.prints.time.first(),
        }
        .map_or(n, |&t| bars.time.partition_point(|&b| b < t));
        for (i, &time) in bars.time.iter().enumerate().take(n).skip(from) {
            if i < first {
                cols.iter_mut().for_each(|c| c.push(f64::NAN));
                continue;
            }
            match id {
                SPREAD_ID => cols[0].push(self.resting.get(time).map_or(f64::NAN, |r| r.spread)),
                DELTA_ID => cols[0].push(self.prints.get(time).map_or(0.0, |p| p.delta)),
                _ => {
                    let last = cols.len() - 1;
                    let before = match i.checked_sub(1) {
                        Some(p) if !(self.config.cvd_reset && day(p) != day(i)) => {
                            Some(cols[last][p]).filter(|v| v.is_finite()).unwrap_or(0.0)
                        }
                        _ => 0.0,
                    };
                    let (lo, hi, d) = self
                        .prints
                        .get(time)
                        .map_or((0.0, 0.0, 0.0), |p| (p.low_delta, p.high_delta, p.delta));
                    if last == 3 {
                        cols[0].push(before);
                        cols[1].push(before + hi);
                        cols[2].push(before + lo);
                    }
                    cols[last].push(before + d);
                }
            }
        }
    }

    pub fn stats(&self) -> FlowStats {
        let mut s = FlowStats {
            estimated: self.estimated,
            trades: self.trades.len(),
            from_ms: self.trades.first().map_or(0, |t| t.time_ms),
            to_ms: self.trades.last().map_or(0, |t| t.time_ms),
            ..Default::default()
        };
        for t in &self.trades {
            *(if t.buy { &mut s.buys } else { &mut s.sells }) += t.size;
        }
        let all = orders(&self.trades);
        let (lo, hi) = all.iter().fold((f64::MAX, 0.0f64), |(a, b), t| {
            (a.min(t.size), b.max(t.size))
        });
        if hi > 0.0 {
            // Each step doubles.
            let first = lo.log2().floor().max(hi.log2() - 40.0).floor();
            let n = (hi.log2().floor() - first) as usize + 1;
            s.sizes = (0..n)
                .map(|i| (2f64.powf(first + i as f64), 0, 0))
                .collect();
            for t in &all {
                let i = (t.size.log2().floor() - first).clamp(0.0, (n - 1) as f64) as usize;
                *(if t.buy {
                    &mut s.sizes[i].1
                } else {
                    &mut s.sizes[i].2
                }) += 1;
            }
        }
        s
    }

    fn note(&self) -> &'static str {
        if self.estimated {
            " (sides estimated from snapshots)"
        } else {
            ""
        }
    }

    /// The candles make room for the footprint: (width, centre offset) in CSS px.
    pub fn candle(&self, spacing: f64) -> Option<(f64, f64)> {
        (self.config.footprint != FootprintMode::Off
            && spacing >= MIN_COLUMN
            && !self.prints.time.is_empty())
        .then(|| {
            let w = (spacing * 0.12).clamp(3.0, 8.0);
            (w, -spacing * 0.5 + w * 0.5 + 2.0)
        })
    }

    pub fn draw(
        &mut self,
        f: &ProfileFrame,
        now_ms: f64,
        back: &mut Vec<Rect>,
        front: &mut Vec<Rect>,
        labels: &mut Vec<Label>,
    ) {
        if !self.wanted() || f.to <= f.from || f.height <= 0.0 {
            return;
        }
        let times = &f.source.time;
        let (t0, t1) = (times[f.from], times[f.to - 1]);
        let x_of = |time: i64| f.time.x_of(times.partition_point(|&t| t < time) as f64);
        let mut notes: Vec<String> = Vec::new();

        for &(a, b) in &self.gaps {
            let i = |ms: i64| times.partition_point(|&t| t * 1000 < ms) as f64;
            let (x0, x1) = (f.time.x_of(i(a) - 0.5), f.time.x_of(i(b) - 0.5));
            if x1 - x0 >= 2.0 && x1 > 0.0 && x0 < f.width {
                back.extend(f.rect(x0, x1, f.top, f.top + f.height, [0.5, 0.52, 0.58, 0.10]));
                if x1.min(f.width) - x0.max(0.0) > 90.0 {
                    let x = (x0.max(0.0) + x1.min(f.width)) * 0.5;
                    labels.push(text(
                        x,
                        f.top + f.height - 12.0,
                        "not recorded".into(),
                        Align::Center,
                        f.text,
                        10,
                    ));
                }
            }
        }

        if self.config.heatmap && self.row > 0.0 {
            self.draw_resting(f, t0, t1, &x_of, back);
            if self.levels > 0 {
                notes.push(format!("resting size, {} levels a side", self.levels));
            }
        }
        if self.row > 0.0 {
            self.draw_profile(f, t0, t1, back);
            match self.config.footprint {
                FootprintMode::Off => {}
                _ if self.prints.time.is_empty() => {}
                _ if f.time.spacing < MIN_COLUMN => {
                    notes.push("zoom in for the footprint".into());
                }
                mode => self.draw_prints(f, mode, t0, t1, &x_of, front, labels),
            }
        }
        self.find_big(now_ms);
        if self.config.big != 0.0 && !self.big.is_empty() {
            let least = self.big.iter().map(|t| t.size).fold(f64::MAX, f64::min);
            notes.push(format!("orders from {}", qty(least)));
        }
        let any = !self.trades.is_empty() || !self.resting.time.is_empty();
        if self.config.on() {
            let what = if any {
                format!("Order flow{}", self.note())
            } else {
                "Order flow: no trades yet".into()
            };
            notes.insert(0, what);
            labels.push(text(
                f.width - 8.0,
                f.top + f.height - 26.0,
                notes.join(" · "),
                Align::Right,
                f.text,
                10,
            ));
        }
    }

    fn draw_resting(
        &self,
        f: &ProfileFrame,
        t0: i64,
        t1: i64,
        x_of: &dyn Fn(i64) -> f64,
        back: &mut Vec<Rect>,
    ) {
        let shift = f.shift(self.row, 4.0);
        let size = self.row * (1u64 << shift) as f64;
        // Several bars per pixel: one of them stands for the rest.
        let step = (1.5 / f.time.spacing).ceil().max(1.0) as usize;
        let half = f.time.spacing * step as f64 * 0.5;
        let shown: Vec<(f64, _)> = self
            .resting
            .range(t0, t1)
            .step_by(step)
            .map(|(t, r)| {
                (
                    x_of(t),
                    (r.sum.merged(shift), f64::from(r.snapshots.max(1))),
                )
            })
            .collect();
        let mut all: Vec<f64> = shown
            .iter()
            .flat_map(|(_, (p, n))| p.qty.iter().map(move |q| q / n))
            .filter(|q| *q > 0.0)
            .collect();
        if all.is_empty() {
            return;
        }
        // The largest few would leave the rest dark.
        let k = (all.len() - 1) * 98 / 100;
        let max = *all.select_nth_unstable_by(k, f64::total_cmp).1;
        for (x, (p, n)) in &shown {
            for (i, q) in p.qty.iter().enumerate() {
                let v = (q / n / max).min(1.0);
                if v < 0.06 {
                    continue;
                }
                let row = p.first + i as i64;
                // Blue through amber.
                let (a, v32) = (0.08 + 0.55 * v, v as f32);
                let c = [
                    0.16 + 0.8 * v32,
                    0.38 + 0.3 * v32,
                    1.0 - 0.86 * v32,
                    a as f32,
                ];
                back.extend(f.rect(x - half, x + half, f.y(row + 1, size), f.y(row, size), c));
            }
        }
    }

    fn draw_profile(&self, f: &ProfileFrame, t0: i64, t1: i64, back: &mut Vec<Rect>) {
        if self.config.profile == FlowProfile::Off {
            return;
        }
        let mut sum = Footprint::default();
        for (_, p) in self.prints.range(t0, t1) {
            sum.buy.add(&p.buy);
            sum.sell.add(&p.sell);
        }
        let shift = f.shift(self.row, 3.0);
        let size = self.row * (1u64 << shift) as f64;
        let rows = sum.merged(shift);
        let split = self.config.profile == FlowProfile::Split;
        let len = |c: &[f64; 2]| {
            if split {
                c[0] + c[1]
            } else {
                (c[1] - c[0]).abs()
            }
        };
        let max = rows.cells.iter().map(len).fold(0.0, f64::max);
        if max <= 0.0 {
            return;
        }
        let k = f.width * 0.18 / max;
        for (i, c) in rows.cells.iter().enumerate() {
            let row = rows.first + i as i64;
            let (y0, y1) = (f.y(row + 1, size) + 0.5, f.y(row, size) - 0.5);
            if split {
                back.extend(f.rect(0.0, c[0] * k, y0, y1, fade(SELL, 0.4)));
                back.extend(f.rect(c[0] * k, (c[0] + c[1]) * k, y0, y1, fade(BUY, 0.4)));
            } else {
                let d = c[1] - c[0];
                let color = if d >= 0.0 { BUY } else { SELL };
                back.extend(f.rect(0.0, d.abs() * k, y0, y1, fade(color, 0.45)));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_prints(
        &self,
        f: &ProfileFrame,
        mode: FootprintMode,
        t0: i64,
        t1: i64,
        x_of: &dyn Fn(i64) -> f64,
        front: &mut Vec<Rect>,
        labels: &mut Vec<Label>,
    ) {
        let sp = f.time.spacing;
        let room = sp
            >= if mode == FootprintMode::Pair {
                76.0
            } else {
                46.0
            };
        let min = if room { 12.0 } else { 3.0 };
        let shift = if self.config.row > 0.0 {
            (self.config.row / self.row).log2().round().clamp(0.0, 40.0) as u32
        } else {
            f.shift(self.row, min)
        };
        let size = self.row * (1u64 << shift) as f64;
        let row_px = (f.price.y_of(f.price.price_at(f.top + f.height * 0.5))
            - f.price
                .y_of(f.price.price_at(f.top + f.height * 0.5) + size))
        .abs();
        let numbers = room && row_px >= 10.0;
        let shown: Vec<(f64, &Footprint, _)> = self
            .prints
            .range(t0, t1)
            .filter(|(_, p)| !p.is_empty())
            .map(|(t, p)| (x_of(t), p, p.merged(shift)))
            .collect();
        let max = shown
            .iter()
            .flat_map(|(_, _, r)| &r.cells)
            .map(|c| match mode {
                FootprintMode::Pair => c[0].max(c[1]),
                FootprintMode::Delta => (c[1] - c[0]).abs(),
                _ => c[0] + c[1],
            })
            .fold(0.0, f64::max);
        if max <= 0.0 {
            return;
        }
        let (cw, _) = self.candle(sp).unwrap_or((0.0, 0.0));
        let alpha = |q: f64| 0.06 + 0.5 * (q / max).sqrt();
        let mut written = 0;
        for (x, p, rows) in &shown {
            let (x0, x1) = (x - sp * 0.5 + cw + 4.0, x + sp * 0.5 - 1.0);
            let mid = (x0 + x1) * 0.5;
            let marks = rows.imbalances(self.config.ratio, self.config.stack, 0.0);
            let poc = rows.poc();
            for (i, c) in rows.cells.iter().enumerate() {
                let row = rows.first + i as i64;
                let (y0, y1) = (f.y(row + 1, size) + 0.5, f.y(row, size) - 0.5);
                if y1 < f.top || y0 > f.top + f.height || c[0] + c[1] <= 0.0 {
                    continue;
                }
                let m = marks[i];
                match mode {
                    FootprintMode::Pair => {
                        let a = |on, q| if on { 0.75 } else { alpha(q) };
                        if c[0] > 0.0 {
                            front.extend(f.rect(x0, mid, y0, y1, fade(SELL, a(m.sell, c[0]))));
                        }
                        if c[1] > 0.0 {
                            front.extend(f.rect(mid, x1, y0, y1, fade(BUY, a(m.buy, c[1]))));
                        }
                    }
                    FootprintMode::Delta => {
                        let d = c[1] - c[0];
                        let color = if d >= 0.0 { BUY } else { SELL };
                        front.extend(f.rect(x0, x1, y0, y1, fade(color, alpha(d.abs()))));
                    }
                    _ => {
                        let color = [0.26, 0.58, 0.98, alpha(c[0] + c[1]) as f32];
                        front.extend(f.rect(x0, x1, y0, y1, color));
                    }
                }
                if m.stacked {
                    let (a, b) = if m.buy {
                        (x1 - 2.0, x1)
                    } else {
                        (x0, x0 + 2.0)
                    };
                    front.extend(f.rect(a, b, y0 - 0.5, y1 + 0.5, if m.buy { BUY } else { SELL }));
                }
                if poc == Some(i) {
                    front.extend(f.rect(x0, x1, y0, y0 + 1.0, POC));
                    front.extend(f.rect(x0, x1, y1 - 1.0, y1, POC));
                }
                let y = (y0 + y1) * 0.5;
                if numbers && y > f.top + 6.0 && y < f.top + f.height - 6.0 && written < MAX_NUMBERS
                {
                    // Over the heatmap's colours the usual grey is hard to read.
                    let strong = |on: bool| {
                        if on || self.config.heatmap {
                            "#ffffff"
                        } else {
                            f.text
                        }
                    };
                    let mut put = |x, s, align, on| {
                        written += 1;
                        labels.push(text(x, y, s, align, strong(on), 10));
                    };
                    match mode {
                        FootprintMode::Pair => {
                            put(mid - 4.0, qty(c[0]), Align::Right, m.sell);
                            put(mid + 4.0, qty(c[1]), Align::Left, m.buy);
                        }
                        FootprintMode::Delta => put(mid, qty(c[1] - c[0]), Align::Center, false),
                        _ => put(mid, qty(c[0] + c[1]), Align::Center, false),
                    }
                }
            }
            // An auction that did not finish: both sides still traded at the extreme.
            let (high, low) = rows.unfinished();
            let end = rows.first + rows.cells.len() as i64;
            for (on, y) in [
                (high, f.y(end, size) - 3.0),
                (low, f.y(rows.first, size) + 3.0),
            ] {
                if on {
                    front.extend(f.rect(mid - 5.0, mid + 5.0, y - 1.0, y + 1.0, POC));
                }
            }
            let y = f.y(rows.first, size) + 14.0;
            if sp >= 40.0 && y > f.top && y < f.top + f.height - 4.0 {
                let color = if p.delta >= 0.0 { "#26a69a" } else { "#ef5350" };
                labels.push(text(
                    mid,
                    y,
                    format!("Δ {}", qty(p.delta)),
                    Align::Center,
                    color,
                    10,
                ));
            }
        }
    }

    /// The orders to mark. A pass over all trades, so at most one a second.
    fn find_big(&mut self, now_ms: f64) {
        let c = self.config.big;
        if c == 0.0 {
            self.big.clear();
            return;
        }
        if self.big_of == self.trades.len() || (self.big_of > 0 && now_ms - self.big_at < 1000.0) {
            return;
        }
        (self.big_of, self.big_at) = (self.trades.len(), now_ms);
        let mut all = orders(&self.trades);
        let least = if c > 0.0 {
            c
        } else if all.is_empty() {
            0.0
        } else {
            let k = all.len() - 1 - all.len() / 500;
            all.select_nth_unstable_by(k, |a, b| a.size.total_cmp(&b.size))
                .1
                .size
        };
        all.retain(|t| t.size >= least);
        all.sort_by_key(|t| t.time_ms);
        self.big = all;
    }

    /// Circles for the big orders, on the drawings layer.
    pub fn bubbles(&self, f: &ProfileFrame, segs: &mut Vec<Segment>) {
        if self.config.big == 0.0 || f.to <= f.from {
            return;
        }
        let times = &f.source.time;
        let bar_of = |ms: i64| match &self.rule {
            Some(r) => r.bar_at(ms),
            // Before the first bar: none.
            None => times.partition_point(|&x| x * 1000 <= ms).wrapping_sub(1),
        };
        let a = self
            .big
            .partition_point(|t| bar_of(t.time_ms).wrapping_add(1) <= f.from);
        let b = self
            .big
            .partition_point(|t| bar_of(t.time_ms).wrapping_add(1) <= f.to);
        let shown = &self.big[a..b.max(a)];
        let max = shown.iter().map(|t| t.size).fold(0.0, f64::max);
        for t in shown {
            let i = bar_of(t.time_ms);
            let at = [
                (f.time.x_of(i as f64) * f.dpr) as f32,
                (f.price.y_of(t.price) * f.dpr) as f32,
            ];
            // The area goes with the size.
            let w = 5.0 + 27.0 * (t.size / max).sqrt();
            segs.push(Segment {
                a: at,
                b: at,
                width: (w * f.dpr) as f32,
                color: fade(if t.buy { BUY } else { SELL }, 0.42),
                ..Default::default()
            });
        }
    }
}

/// Bars narrower than this (CSS px) show no footprint.
const MIN_COLUMN: f64 = 9.0;

fn text(x: f64, y: f64, s: String, align: Align, color: &'static str, px: u16) -> Label {
    Label {
        x: x as f32,
        y: y as f32,
        text: s,
        align,
        color: color.into(),
        background: None,
        bold: false,
        font: px * 4,
    }
}

/// A size in few characters.
fn qty(v: f64) -> String {
    match v.abs() {
        a if a >= 10_000.0 => format::volume(v),
        a if a >= 100.0 => format!("{v:.0}"),
        a if a >= 0.01 || a == 0.0 => {
            let s = format!("{v:.2}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        _ => format!("{v:.4}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(time_ms: i64, price: f64, size: f64, buy: bool) -> Trade {
        Trade {
            time_ms,
            price,
            size,
            buy,
        }
    }

    fn minutes(n: i64) -> Bars {
        let mut b = Bars::default();
        for i in 0..n {
            b.push(i * 60, 100.0, 101.0, 99.0, 100.0, 1.0);
        }
        b
    }

    fn on(cvd: CvdMode) -> Flow {
        let mut f = Flow::default();
        f.set_config(FlowConfig {
            cvd,
            ..Default::default()
        });
        f
    }

    #[test]
    fn cumulative_delta_matches_a_recount_and_live_equals_backfilled() {
        let bars = minutes(10);
        let all: Vec<Trade> = (0..400)
            .map(|i| {
                t(
                    125_000 + i * 1_100,
                    100.0 + (i % 7) as f64 * 0.05,
                    1.0 + (i % 5) as f64,
                    i % 3 != 0,
                )
            })
            .collect();
        let mut live = on(CvdMode::Candles);
        let mut cols = Vec::new();
        for chunk in all.chunks(13) {
            live.push(chunk.iter().copied());
            live.apply(&bars);
            let from = live.dirty.take().unwrap();
            live.fill(CVD_ID, &mut cols, &bars, 0, from);
        }
        let mut brute = [f64::NAN; 10];
        let mut sum = 0.0;
        for (i, b) in brute.iter_mut().enumerate().skip(2) {
            sum += all
                .iter()
                .filter(|t| t.time_ms / 60_000 == i as i64)
                .map(Trade::signed)
                .sum::<f64>();
            *b = sum;
        }
        assert!(cols[3][1].is_nan() && brute[1].is_nan());
        assert_eq!(cols[3][2..], brute[2..]);
        // The second half first, then the first: the same.
        let mut back = on(CvdMode::Candles);
        back.push(all[200..].iter().copied());
        back.apply(&bars);
        back.push(all[..200].iter().copied());
        back.apply(&bars);
        let mut again = Vec::new();
        back.fill(CVD_ID, &mut again, &bars, 0, 0);
        for c in 0..4 {
            assert_eq!(again[c][2..], cols[c][2..]);
        }
    }

    #[test]
    fn cumulative_delta_starts_afresh_each_session() {
        let mut bars = Bars::default();
        for time in [0, 60, 86_400, 86_460] {
            bars.push(time, 1.0, 1.0, 1.0, 1.0, 1.0);
        }
        let mut f = on(CvdMode::Line);
        f.push([
            t(0, 1.0, 5.0, true),
            t(60_000, 1.0, 2.0, false),
            t(86_400_000, 1.0, 1.0, true),
        ]);
        f.apply(&bars);
        let mut cols = Vec::new();
        f.fill(CVD_ID, &mut cols, &bars, 0, 0);
        assert_eq!(cols[0], [5.0, 3.0, 1.0, 1.0]);
        f.config.cvd_reset = false;
        f.fill(CVD_ID, &mut cols, &bars, 0, 0);
        assert_eq!(cols[0], [5.0, 3.0, 4.0, 4.0]);
    }

    #[test]
    fn flow_bars_and_their_footprints_agree() {
        let mut f = Flow::default();
        f.set_rule(FlowRule::parse("trades:10"));
        let all: Vec<Trade> = (0..95)
            .map(|i| t(i * 50, 100.0 + (i % 4) as f64, 2.0, i % 2 == 0))
            .collect();
        let mut bars = Bars::default();
        for c in all.chunks(7) {
            f.push(c.iter().copied());
            let tail = f.build_bars().unwrap();
            bars.splice_tail(&tail);
        }
        assert_eq!(bars.len(), 10);
        for i in 0..bars.len() {
            assert_eq!(f.prints.get(bars.time[i]).unwrap().total(), bars.volume[i]);
        }
        assert!(f.build_bars().is_none());
    }

    #[test]
    fn nothing_is_kept_while_off() {
        let mut f = Flow::default();
        f.push([t(0, 1.0, 1.0, true)]);
        assert!(f.trades.is_empty());
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(qty(0.0), "0");
        assert_eq!(qty(-0.5), "-0.5");
        assert_eq!(qty(1234.0), "1234");
        assert_eq!(qty(0.0012), "0.0012");
    }
}
