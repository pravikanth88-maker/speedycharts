//! Order flow (docs/ARCHITECTURE.md sections 18.3 and 18.4): trades with the side that
//! started them, footprints per bar, delta, imbalances and resting size by price.

use crate::Bars;
use crate::profile::{Profile, bin_of};
use crate::scale::nice_step;

/// One trade. `buy`: the buyer took the offer (else the seller hit the bid).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trade {
    /// Milliseconds since the Unix epoch (UTC).
    pub time_ms: i64,
    pub price: f64,
    pub size: f64,
    pub buy: bool,
}

impl Trade {
    pub fn valid(&self) -> bool {
        self.price.is_finite() && self.price > 0.0 && self.size.is_finite() && self.size > 0.0
    }

    /// Size, negative for a sell.
    pub fn signed(&self) -> f64 {
        if self.buy { self.size } else { -self.size }
    }
}

/// A snapshot of the market from a source that does not send every trade (Kite).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub time_ms: i64,
    pub last: f64,
    /// Volume traded today so far.
    pub volume: f64,
    /// Best bid and ask; 0 when unknown.
    pub bid: f64,
    pub ask: f64,
}

/// Turns snapshots into estimated trades: the volume between two snapshots is one trade
/// at the last price. Its side is the quote rule against the previous quote (at or above
/// the ask: buy; at or below the bid: sell), else the tick rule (up: buy; down: sell).
#[derive(Clone, Debug, Default)]
pub struct Estimator {
    prev: Option<Snapshot>,
    buy: bool,
}

impl Estimator {
    pub fn push(&mut self, s: Snapshot) -> Option<Trade> {
        if !(s.last.is_finite() && s.last > 0.0) {
            return None;
        }
        // The first one only sets the base: what traded before it is not known.
        let p = self.prev.replace(s)?;
        if p.ask > 0.0 && s.last >= p.ask {
            self.buy = true;
        } else if p.bid > 0.0 && s.last <= p.bid {
            self.buy = false;
        } else if s.last != p.last {
            self.buy = s.last > p.last;
        } // unchanged between the quotes: as before
        // A lower total is a new day: its volume so far was traded unseen.
        let size = s.volume - p.volume;
        (size > 0.0).then_some(Trade {
            time_ms: s.time_ms,
            price: s.last,
            size,
            buy: self.buy,
        })
    }

    /// The stream broke off: the next snapshot starts afresh.
    pub fn reset(&mut self) {
        self.prev = None;
    }
}

/// Price rows fine enough to show any footprint: a round step near 0.001% of the price,
/// never finer than the instrument's own prices.
pub fn base_row(price: f64, prices: impl Iterator<Item = f64>) -> f64 {
    let mut decimals = 0u32;
    for p in prices.take(500) {
        while decimals < 8 {
            let scaled = p * 10f64.powi(decimals as i32);
            if (scaled - scaled.round()).abs() < 1e-6 * scaled.abs().max(1.0) {
                break;
            }
            decimals += 1;
        }
    }
    nice_step((price * 1e-5).max(10f64.powi(-(decimals as i32)) * 0.999))
}

/// What traded at each price in one bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint {
    pub sell: Profile,
    pub buy: Profile,
    pub trades: u32,
    /// Lowest and highest running delta inside the bar, from 0 at its start.
    pub low_delta: f64,
    pub high_delta: f64,
    /// Buys minus sells.
    pub delta: f64,
}

impl Footprint {
    pub fn add(&mut self, t: &Trade, bin: f64) {
        let side = if t.buy { &mut self.buy } else { &mut self.sell };
        side.add_at(t.price, t.size, bin);
        self.trades += 1;
        self.delta += t.signed();
        self.low_delta = self.low_delta.min(self.delta);
        self.high_delta = self.high_delta.max(self.delta);
    }

    pub fn is_empty(&self) -> bool {
        self.trades == 0
    }

    pub fn total(&self) -> f64 {
        self.buy.total() + self.sell.total()
    }

    /// Rows `2^shift` times higher.
    pub fn merged(&self, shift: u32) -> Rows {
        let (s, b) = (self.sell.merged(shift), self.buy.merged(shift));
        let (first, end) = match (s.is_empty(), b.is_empty()) {
            (true, true) => (0, 0),
            (true, false) => (b.first, b.end()),
            (false, true) => (s.first, s.end()),
            _ => (s.first.min(b.first), s.end().max(b.end())),
        };
        Rows {
            first,
            cells: (first..end).map(|r| [s.at(r), b.at(r)]).collect(),
        }
    }
}

/// Footprint rows as drawn: `[sell, buy]` from row `first` up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub first: i64,
    pub cells: Vec<[f64; 2]>,
}

/// Which side of a row is imbalanced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imbalance {
    pub sell: bool,
    pub buy: bool,
    /// Part of a run of at least the asked length.
    pub stacked: bool,
}

impl Rows {
    /// The row with the most volume.
    pub fn poc(&self) -> Option<usize> {
        let q = |c: &[f64; 2]| c[0] + c[1];
        (0..self.cells.len())
            .filter(|&i| q(&self.cells[i]) > 0.0)
            .max_by(|&a, &b| q(&self.cells[a]).total_cmp(&q(&self.cells[b])))
    }

    /// Diagonal imbalances: buys at a price against sells one row lower (what buyers
    /// lifted against what sellers hit in the same quote), and the other way round.
    /// Rows under `min` do not count.
    pub fn imbalances(&self, ratio: f64, stack: usize, min: f64) -> Vec<Imbalance> {
        let n = self.cells.len();
        let mut out = vec![Imbalance::default(); n];
        for (i, m) in out.iter_mut().enumerate() {
            let [sell, buy] = self.cells[i];
            let below = if i > 0 { self.cells[i - 1][0] } else { 0.0 };
            let above = self.cells.get(i + 1).map_or(0.0, |c| c[1]);
            // The outermost rows have nothing on their diagonal to compare with.
            m.buy = i > 0 && buy > min && buy >= ratio * below;
            m.sell = i + 1 < n && sell > min && sell >= ratio * above;
        }
        for side in [true, false] {
            let on = |m: &Imbalance| if side { m.buy } else { m.sell };
            let mut i = 0;
            while i < n {
                let len = out[i..].iter().take_while(|m| on(m)).count();
                if len >= stack.max(2) {
                    for m in &mut out[i..i + len] {
                        m.stacked = true;
                    }
                }
                i += len.max(1);
            }
        }
        out
    }

    /// (high, low) unfinished: both sides traded at the bar's extreme price.
    pub fn unfinished(&self) -> (bool, bool) {
        let both = |c: Option<&[f64; 2]>| c.is_some_and(|c| c[0] > 0.0 && c[1] > 0.0);
        (both(self.cells.last()), both(self.cells.first()))
    }
}

/// Sizes at each price, resting in the book.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Depth {
    pub time_ms: i64,
    /// (price, size), best first.
    pub bids: Vec<(f64, f64)>,
    pub asks: Vec<(f64, f64)>,
}

impl Depth {
    pub fn spread(&self) -> Option<f64> {
        Some(self.asks.first()?.0 - self.bids.first()?.0)
    }
}

/// Average resting size per row over the snapshots of one bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resting {
    pub sum: Profile,
    pub snapshots: u32,
    pub spread: f64,
}

/// Bars that close by what traded instead of by the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlowRule {
    /// After this many trades.
    Trades(f64),
    Volume(f64),
    /// When high minus low reaches this many price units.
    Range(f64),
    /// When buys minus sells reaches this, either way.
    Delta(f64),
    /// When trades are more one-sided than usual: the running sum of signs passes what
    /// the recent balance makes likely for a bar of about this many trades.
    Imbalance(f64),
}

impl FlowRule {
    /// "trades:500", "volume:100", "range:50", "delta:20", "imbalance:200".
    pub fn parse(s: &str) -> Option<FlowRule> {
        let (kind, n) = s.split_once(':')?;
        let n: f64 = n.parse().ok().filter(|n: &f64| n.is_finite() && *n > 0.0)?;
        Some(match kind {
            "trades" => FlowRule::Trades(n),
            "volume" => FlowRule::Volume(n),
            "range" => FlowRule::Range(n),
            "delta" => FlowRule::Delta(n),
            "imbalance" => FlowRule::Imbalance(n),
            _ => return None,
        })
    }
}

/// Builds such bars. A bar's time is its first trade's second, moved on where bars are
/// quicker than that, since times on a chart must increase.
#[derive(Clone, Debug)]
pub struct FlowBars {
    rule: FlowRule,
    pub bars: Bars,
    /// The last trade of each bar, in ms: bar times are whole seconds, and many bars can
    /// close within one.
    ends: Vec<i64>,
    open: bool,
    trades: f64,
    delta: f64,
    signs: f64,
    /// Average |sign| per trade of recent bars, for `Imbalance`.
    skew: f64,
}

impl FlowBars {
    pub fn new(rule: FlowRule) -> Self {
        Self {
            rule,
            bars: Bars::default(),
            ends: Vec::new(),
            open: false,
            trades: 0.0,
            delta: 0.0,
            signs: 0.0,
            skew: 0.1,
        }
    }

    /// The same rule with nothing built yet.
    pub fn restarted(&self) -> Self {
        Self::new(self.rule)
    }

    /// The bar with the trades of moment `ms` (the first, if they were split).
    pub fn bar_at(&self, ms: i64) -> usize {
        self.ends.partition_point(|&e| e < ms)
    }

    /// Add a trade; returns the index of its bar.
    pub fn push(&mut self, t: &Trade) -> Option<usize> {
        if !t.valid() {
            return None;
        }
        let b = &mut self.bars;
        if !self.open {
            let time = t.time_ms.div_euclid(1000);
            let time = b.time.last().map_or(time, |&p| time.max(p + 1));
            b.push(time, t.price, t.price, t.price, t.price, 0.0);
            self.ends.push(t.time_ms);
            self.open = true;
            (self.trades, self.delta, self.signs) = (0.0, 0.0, 0.0);
        }
        let i = b.len() - 1;
        b.high[i] = b.high[i].max(t.price);
        b.low[i] = b.low[i].min(t.price);
        b.close[i] = t.price;
        b.volume[i] += t.size;
        self.ends[i] = t.time_ms;
        self.trades += 1.0;
        self.delta += t.signed();
        self.signs += if t.buy { 1.0 } else { -1.0 };
        let done = match self.rule {
            FlowRule::Trades(n) => self.trades >= n,
            FlowRule::Volume(v) => b.volume[i] >= v,
            FlowRule::Range(r) => b.high[i] - b.low[i] >= r * (1.0 - 1e-9),
            FlowRule::Delta(d) => self.delta.abs() >= d,
            FlowRule::Imbalance(n) => {
                self.signs.abs() >= n * self.skew.max(1.0 / n.sqrt()).min(1.0)
                    || self.trades >= 20.0 * n
            }
        };
        if done {
            self.open = false;
            self.skew = 0.9 * self.skew + 0.1 * (self.signs.abs() / self.trades);
        }
        Some(i)
    }
}

/// Trades that arrived as one order (same moment, same side), joined.
pub fn orders(trades: &[Trade]) -> Vec<Trade> {
    let mut out: Vec<Trade> = Vec::new();
    for t in trades.iter().filter(|t| t.valid()) {
        match out.last_mut() {
            Some(o) if o.time_ms == t.time_ms && o.buy == t.buy => {
                o.price = (o.price * o.size + t.price * t.size) / (o.size + t.size);
                o.size += t.size;
            }
            _ => out.push(*t),
        }
    }
    out
}

/// Bin a price falls in; for callers that keep their own rows.
pub fn row_of(price: f64, bin: f64) -> i64 {
    bin_of(price, bin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn trades(n: usize, seed: u64) -> Vec<Trade> {
        let mut s = seed;
        let mut next = move || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (s >> 33) as f64 / (1u64 << 31) as f64
        };
        let mut p = 1000.0f64;
        (0..n)
            .map(|i| {
                p = ((p + (next() - 0.5) * 0.4) * 20.0).round() / 20.0;
                Trade {
                    time_ms: i as i64 * 137,
                    price: p,
                    size: (1.0 + next() * 50.0).round(),
                    buy: next() > 0.48,
                }
            })
            .collect()
    }

    #[test]
    fn a_footprint_is_a_recount_of_the_trades() {
        let all = trades(20_000, 5);
        let mut f = Footprint::default();
        // Prices are multiples of 0.05: count in those units.
        let mut brute: BTreeMap<i64, [f64; 2]> = BTreeMap::new();
        let (mut d, mut lo, mut hi) = (0.0f64, 0.0f64, 0.0f64);
        for t in &all {
            f.add(t, 0.05);
            brute.entry((t.price / 0.05).round() as i64).or_default()[t.buy as usize] += t.size;
            d += t.signed();
            lo = lo.min(d);
            hi = hi.max(d);
        }
        let rows = f.merged(0);
        for (i, c) in rows.cells.iter().enumerate() {
            let b = brute
                .get(&(rows.first + i as i64))
                .copied()
                .unwrap_or_default();
            assert_eq!(*c, b);
        }
        assert_eq!((f.delta, f.low_delta, f.high_delta), (d, lo, hi));
        assert_eq!(f.total(), all.iter().map(|t| t.size).sum::<f64>());
        // Merging rows keeps the totals.
        let m: f64 = f.merged(3).cells.iter().flatten().sum();
        assert_eq!(m, f.total());
    }

    #[test]
    fn imbalances_compare_diagonally() {
        let r = Rows {
            first: 0,
            cells: vec![
                [10.0, 0.0],
                [10.0, 30.0],
                [10.0, 30.0],
                [2.0, 30.0],
                [1.0, 1.0],
            ],
        };
        let m = r.imbalances(3.0, 3, 0.0);
        // Row 1's buys (30) against row 0's sells (10), and so on up.
        assert!(!m[0].buy && m[1].buy && m[2].buy && m[3].buy);
        assert!(m[1].stacked && m[2].stacked && m[3].stacked && !m[4].stacked);
        // Row 4: 1 bought against 2 sold below.
        assert!(!m[4].buy);
        assert_eq!(r.unfinished(), (true, false));
        assert_eq!(r.poc(), Some(2));
    }

    #[test]
    fn snapshots_become_estimated_trades() {
        let mut e = Estimator::default();
        let s = |time_ms, last, volume, bid, ask| Snapshot {
            time_ms,
            last,
            volume,
            bid,
            ask,
        };
        assert_eq!(e.push(s(0, 100.0, 5000.0, 99.9, 100.1)), None);
        let t = e.push(s(1000, 100.1, 5200.0, 100.0, 100.2)).unwrap();
        assert_eq!((t.size, t.buy), (200.0, true)); // at the ask
        let t = e.push(s(2000, 100.0, 5250.0, 99.9, 100.1)).unwrap();
        assert_eq!((t.size, t.buy), (50.0, false)); // at the bid
        assert_eq!(e.push(s(3000, 100.0, 5250.0, 99.9, 100.1)), None);
        let t = e.push(s(4000, 100.05, 5260.0, 0.0, 0.0)).unwrap();
        assert!(t.buy); // between the quotes: up-tick
        assert!(e.push(s(5000, 100.05, 5270.0, 0.0, 0.0)).unwrap().buy); // no change
        assert_eq!(e.push(s(6000, 101.0, 10.0, 0.0, 0.0)), None); // a new day
        e.reset();
        assert_eq!(e.push(s(7000, 101.0, 90.0, 0.0, 0.0)), None);
    }

    #[test]
    fn many_bars_in_one_second_keep_their_trades_apart() {
        let mut b = FlowBars::new(FlowRule::Trades(2.0));
        for i in 0..8 {
            b.push(&Trade {
                time_ms: 5_000 + i * 10,
                price: 1.0,
                size: 1.0,
                buy: true,
            });
        }
        assert_eq!(b.bars.time, [5, 6, 7, 8]);
        let at: Vec<_> = [5_000, 5_010, 5_020, 5_050, 5_070]
            .map(|t| b.bar_at(t))
            .into();
        assert_eq!(at, [0, 0, 1, 2, 3]);
    }

    #[test]
    fn bars_close_by_their_rule_and_keep_all_volume() {
        let all = trades(30_000, 9);
        let total: f64 = all.iter().map(|t| t.size).sum();
        for rule in [
            "trades:250",
            "volume:5000",
            "range:1",
            "delta:400",
            "imbalance:100",
        ] {
            let mut b = FlowBars::new(FlowRule::parse(rule).unwrap());
            let mut count = BTreeMap::<usize, (f64, f64)>::new();
            for t in &all {
                let c = count.entry(b.push(t).unwrap()).or_default();
                c.0 += 1.0;
                c.1 += t.signed();
            }
            let bars = &b.bars;
            assert!(bars.len() > 20, "{rule}: {} bars", bars.len());
            assert!(bars.time.windows(2).all(|w| w[0] < w[1]));
            assert!((bars.volume.iter().sum::<f64>() - total).abs() < 1e-6);
            for i in 0..bars.len() - 1 {
                match b.rule {
                    FlowRule::Trades(n) => assert_eq!(count[&i].0, n),
                    FlowRule::Volume(v) => {
                        assert!(bars.volume[i] >= v && bars.volume[i] < v + 51.0)
                    }
                    FlowRule::Range(r) => assert!(bars.high[i] - bars.low[i] >= r - 1e-6),
                    FlowRule::Delta(d) => assert!(count[&i].1.abs() >= d),
                    FlowRule::Imbalance(_) => {}
                }
            }
        }
        assert_eq!(FlowRule::parse("range:0"), None);
        assert_eq!(FlowRule::parse("1m"), None);
    }

    #[test]
    fn rows_follow_the_instrument() {
        assert_eq!(base_row(1244.0, [1244.05, 1243.9].into_iter()), 0.02);
        assert_eq!(base_row(100_000.0, [99_999.99].into_iter()), 1.0);
        assert_eq!(base_row(24_000.0, [24_000.0, 24_001.0].into_iter()), 1.0);
    }

    #[test]
    fn one_order_is_one_trade() {
        let t = |time_ms, price, size, buy| Trade {
            time_ms,
            price,
            size,
            buy,
        };
        let o = orders(&[
            t(1, 10.0, 1.0, true),
            t(1, 12.0, 1.0, true),
            t(1, 9.0, 4.0, false),
            t(2, 9.0, 4.0, false),
        ]);
        assert_eq!(o.len(), 3);
        assert_eq!((o[0].price, o[0].size), (11.0, 2.0));
    }
}
