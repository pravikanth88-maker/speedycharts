//! Price profiles: how much of something (volume, time) happened at each price
//! (docs/ARCHITECTURE.md section 18).
//!
//! A bin `i` holds prices in `[i × bin, (i + 1) × bin)`. A bar's volume is spread evenly
//! over its high-low range, so profiles over neighbouring windows add up exactly to the
//! profile over both, which is what the cached pyramid below relies on.

use crate::Bars;
use crate::scale::nice_step;
use crate::time::{civil_from_days, days_from_civil};

/// A quantity per price bin, from bin `first` up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub first: i64,
    pub qty: Vec<f64>,
}

/// Most bins one profile may span; a wild price cannot ask for more memory than this.
const MAX_BINS: i64 = 200_000;

/// The bin holding `price`.
pub fn bin_of(price: f64, bin: f64) -> i64 {
    // Prices on a bin edge must not fall below it through rounding.
    (price / bin + 1e-9).floor() as i64
}

impl Profile {
    pub fn is_empty(&self) -> bool {
        self.qty.is_empty()
    }

    pub fn total(&self) -> f64 {
        self.qty.iter().sum()
    }

    /// Bin after the last.
    pub fn end(&self) -> i64 {
        self.first + self.qty.len() as i64
    }

    pub fn at(&self, bin: i64) -> f64 {
        usize::try_from(bin - self.first)
            .ok()
            .and_then(|i| self.qty.get(i))
            .copied()
            .unwrap_or(0.0)
    }

    /// Make room for bins `[from, to)`. False if the profile would become absurdly large.
    fn cover(&mut self, from: i64, to: i64) -> bool {
        if self.qty.is_empty() {
            if to - from > MAX_BINS {
                return false;
            }
            self.first = from;
            self.qty.resize((to - from) as usize, 0.0);
            return true;
        }
        let (a, b) = (self.first.min(from), self.end().max(to));
        if b - a > MAX_BINS {
            return false;
        }
        if a < self.first {
            let grow = (self.first - a) as usize;
            self.qty.splice(0..0, std::iter::repeat_n(0.0, grow));
            self.first = a;
        }
        self.qty.resize((b - a) as usize, 0.0);
        true
    }

    /// Add `v` at one price.
    pub fn add_at(&mut self, price: f64, v: f64, bin: f64) {
        let b = bin_of(price, bin);
        if price.is_finite() && v.is_finite() && self.cover(b, b + 1) {
            self.qty[(b - self.first) as usize] += v;
        }
    }

    /// Spread `v` evenly over prices `lo..=hi`.
    pub fn add_range(&mut self, lo: f64, hi: f64, v: f64, bin: f64) {
        if !(lo.is_finite() && hi.is_finite() && v.is_finite() && v > 0.0 && hi >= lo) {
            return;
        }
        let (a, b) = (bin_of(lo, bin), bin_of(hi, bin));
        if a == b {
            return self.add_at(lo, v, bin);
        }
        if !self.cover(a, b + 1) {
            return;
        }
        let per = v / (hi - lo);
        for i in a..=b {
            let from = (i as f64 * bin).max(lo);
            let to = ((i + 1) as f64 * bin).min(hi);
            self.qty[(i - self.first) as usize] += (to - from).max(0.0) * per;
        }
    }

    pub fn add(&mut self, other: &Profile) {
        if other.is_empty() || !self.cover(other.first, other.end()) {
            return;
        }
        let at = (other.first - self.first) as usize;
        for (a, b) in self.qty[at..].iter_mut().zip(&other.qty) {
            *a += b;
        }
    }

    pub fn of_bars(bars: &Bars, from: usize, to: usize, bin: f64) -> Profile {
        let mut p = Profile::default();
        for i in from..to.min(bars.len()) {
            p.add_range(bars.low[i], bars.high[i], bars.volume[i], bin);
        }
        p
    }

    /// The bin with the most; of equals, the one nearest the middle of the profile.
    pub fn poc(&self) -> Option<i64> {
        let mid = (self.qty.len() as f64 - 1.0) / 2.0;
        let mut best: Option<usize> = None;
        for (i, &q) in self.qty.iter().enumerate() {
            let better = match best {
                None => q > 0.0,
                Some(b) => {
                    q > self.qty[b]
                        || (q == self.qty[b] && (i as f64 - mid).abs() < (b as f64 - mid).abs())
                }
            };
            if better {
                best = Some(i);
            }
        }
        best.map(|i| self.first + i as i64)
    }

    /// (POC, lowest and highest bin of the value area): from the POC outward, two bins at
    /// a time on the side with more, until `share` of the total is inside.
    pub fn value_area(&self, share: f64) -> Option<(i64, i64, i64)> {
        let poc = self.poc()?;
        let want = self.total() * share.clamp(0.0, 1.0);
        let n = self.qty.len();
        let (mut lo, mut hi) = ((poc - self.first) as usize, (poc - self.first) as usize);
        let mut have = self.qty[lo];
        while have < want * (1.0 - 1e-12) && (lo > 0 || hi + 1 < n) {
            let up: f64 = self.qty[hi + 1..(hi + 3).min(n)].iter().sum();
            let down: f64 = self.qty[lo.saturating_sub(2)..lo].iter().sum();
            if lo == 0 || (hi + 1 < n && up >= down) {
                hi = (hi + 2).min(n - 1);
                have += up;
            } else {
                lo = lo.saturating_sub(2);
                have += down;
            }
        }
        Some((poc, self.first + lo as i64, self.first + hi as i64))
    }

    /// The same profile with `2^shift` bins merged into one, for display.
    pub fn merged(&self, shift: u32) -> Profile {
        let mut out = Profile::default();
        if self.is_empty() {
            return out;
        }
        out.first = self.first >> shift;
        out.qty
            .resize((((self.end() - 1) >> shift) - out.first + 1) as usize, 0.0);
        for (i, q) in self.qty.iter().enumerate() {
            out.qty[(((self.first + i as i64) >> shift) - out.first) as usize] += q;
        }
        out
    }
}

/// High- and low-volume nodes of a (merged) profile: rows that top or bottom their
/// neighbourhood and stand clearly above or below the average row.
pub fn nodes(p: &Profile) -> (Vec<i64>, Vec<i64>) {
    let n = p.qty.len();
    let (mut high, mut low) = (Vec::new(), Vec::new());
    if n < 5 {
        return (high, low);
    }
    let mean = p.total() / n as f64;
    for i in 2..n - 2 {
        let q = p.qty[i];
        let near = [i - 2, i - 1, i + 1, i + 2].map(|j| p.qty[j]);
        if q > 1.3 * mean && near.iter().all(|&v| v <= q) {
            high.push(p.first + i as i64);
        } else if q < 0.5 * mean && near.iter().all(|&v| v >= q) {
            low.push(p.first + i as i64);
        }
    }
    (high, low)
}

/// A bin size for an instrument: a round number near 0.02% of its price.
pub fn default_bin(bars: &Bars) -> f64 {
    let last = bars.close.iter().rev().find(|c| c.is_finite() && **c > 0.0);
    nice_step(last.copied().unwrap_or(1.0) * 0.0002)
}

/// How sessions are joined into one profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    Day,
    Week,
    Month,
}

impl Group {
    /// The group a day (since 1970, exchange time) belongs to, as its first day.
    pub fn start(self, day: i64) -> i64 {
        match self {
            Group::Day => day,
            // 1970-01-01 was a Thursday; weeks start on Monday.
            Group::Week => day - (day + 3).rem_euclid(7),
            Group::Month => {
                let d = civil_from_days(day);
                days_from_civil(d.year, d.month, 1)
            }
        }
    }
}

/// One trading day of the bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Session {
    /// Days since 1970 in exchange time.
    pub day: i64,
    /// Bars `[from, to)`.
    pub from: usize,
    pub to: usize,
    pub low: f64,
    pub high: f64,
}

/// Sessions joined at each step up the pyramid.
const FAN: usize = 16;

/// The volume profile of every session, and of every 16, 256, … sessions, so a profile
/// over any window is a sum of a few dozen of them plus the bars at its two edges.
#[derive(Clone, Debug, Default)]
pub struct ProfilePyramid {
    pub bin: f64,
    offset: i64,
    pub sessions: Vec<Session>,
    levels: Vec<Vec<Profile>>,
}

impl ProfilePyramid {
    pub fn new(bars: &Bars, bin: f64, utc_offset_secs: i64) -> Self {
        let mut p = ProfilePyramid {
            bin,
            offset: utc_offset_secs,
            ..Default::default()
        };
        p.update_from(bars, 0);
        p
    }

    /// Rebuild from bar `from` on (bars were added or changed from there). Returns the
    /// first session that changed.
    pub fn update_from(&mut self, bars: &Bars, from: usize) -> usize {
        let keep = self.sessions.partition_point(|s| s.to <= from);
        // A new bar may extend the last kept session.
        let keep = keep.min(self.sessions.len().saturating_sub(1));
        let mut i = self.sessions.get(keep).map_or(0, |s| s.from);
        self.sessions.truncate(keep);
        if self.levels.is_empty() {
            self.levels.push(Vec::new());
        }
        self.levels[0].truncate(keep);
        while i < bars.len() {
            let day = (bars.time[i] + self.offset).div_euclid(86_400);
            let start = i;
            let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
            while i < bars.len() && (bars.time[i] + self.offset).div_euclid(86_400) == day {
                low = low.min(bars.low[i]);
                high = high.max(bars.high[i]);
                i += 1;
            }
            self.sessions.push(Session {
                day,
                from: start,
                to: i,
                low,
                high,
            });
            self.levels[0].push(Profile::of_bars(bars, start, i, self.bin));
        }
        let mut level = 0;
        let mut first = keep;
        while self.levels[level].len() > FAN {
            first /= FAN;
            if self.levels.len() == level + 1 {
                self.levels.push(Vec::new());
            }
            let (below, above) = self.levels.split_at_mut(level + 1);
            above[0].truncate(first);
            for chunk in below[level].chunks(FAN).skip(first) {
                let mut p = Profile::default();
                for c in chunk {
                    p.add(c);
                }
                above[0].push(p);
            }
            level += 1;
        }
        self.levels.truncate(level + 1);
        keep
    }

    pub fn session(&self, i: usize) -> &Profile {
        &self.levels[0][i]
    }

    /// The profile of sessions `[a, b)`.
    pub fn sessions_profile(&self, a: usize, b: usize) -> Profile {
        let mut out = Profile::default();
        let b = b.min(self.sessions.len());
        let mut i = a;
        while i < b {
            // The largest cached block that starts here and fits.
            let (mut level, mut size) = (0, 1);
            while level + 1 < self.levels.len()
                && i.is_multiple_of(size * FAN)
                && i + size * FAN <= b
            {
                size *= FAN;
                level += 1;
            }
            out.add(&self.levels[level][i / size]);
            i += size;
        }
        out
    }

    /// The profile of bars `[from, to)`.
    pub fn range(&self, bars: &Bars, from: usize, to: usize) -> Profile {
        let to = to.min(bars.len());
        if from >= to {
            return Profile::default();
        }
        // Whole sessions inside the window come from the cache.
        let a = self.sessions.partition_point(|s| s.from < from);
        let b = self.sessions.partition_point(|s| s.to <= to);
        if a >= b {
            return Profile::of_bars(bars, from, to, self.bin);
        }
        let mut p = self.sessions_profile(a, b);
        p.add(&Profile::of_bars(
            bars,
            from,
            self.sessions[a].from,
            self.bin,
        ));
        p.add(&Profile::of_bars(
            bars,
            self.sessions[b - 1].to,
            to,
            self.bin,
        ));
        p
    }

    /// Runs of sessions `[a, b)` in the same group.
    pub fn groups(&self, group: Group) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut key = None;
        for (i, s) in self.sessions.iter().enumerate() {
            let k = group.start(s.day);
            if key == Some(k) {
                out.last_mut().expect("a group is open").1 = i + 1;
            } else {
                out.push((i, i + 1));
                key = Some(k);
            }
        }
        out
    }
}

/// One session's Market Profile: which periods traded at each price.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tpo {
    pub first: i64,
    /// Per bin, bit `p` is set when period `p` traded there.
    pub periods: Vec<u128>,
    /// Bins of the initial balance (the first `ib` periods), low and high.
    pub initial: (i64, i64),
    pub open: i64,
    pub close: i64,
    /// Length of the period used, in seconds.
    pub period_secs: i64,
}

impl Tpo {
    /// From bars `[from, to)` of one session. `period_secs` grows if the session would
    /// need more than 128 periods; `ib` periods form the initial balance.
    pub fn of_bars(
        bars: &Bars,
        from: usize,
        to: usize,
        bin: f64,
        period_secs: i64,
        ib: u32,
    ) -> Option<Tpo> {
        let to = to.min(bars.len());
        if from >= to {
            return None;
        }
        let start = bars.time[from];
        let span = bars.time[to - 1] - start + 1;
        let mut period = period_secs.max(60);
        while span > period * 128 {
            period *= 2;
        }
        let (mut a, mut b) = (i64::MAX, i64::MIN);
        for i in from..to {
            if bars.low[i].is_finite() && bars.high[i].is_finite() {
                a = a.min(bin_of(bars.low[i], bin));
                b = b.max(bin_of(bars.high[i], bin));
            }
        }
        if a > b || b - a >= MAX_BINS {
            return None;
        }
        let mut periods = vec![0u128; (b - a + 1) as usize];
        let mut initial = (i64::MAX, i64::MIN);
        for i in from..to {
            if !(bars.low[i].is_finite() && bars.high[i].is_finite()) {
                continue;
            }
            let p = ((bars.time[i] - start) / period) as u32;
            let (lo, hi) = (bin_of(bars.low[i], bin), bin_of(bars.high[i], bin));
            for q in &mut periods[(lo - a) as usize..=(hi - a) as usize] {
                *q |= 1 << p;
            }
            if p < ib {
                initial = (initial.0.min(lo), initial.1.max(hi));
            }
        }
        Some(Tpo {
            first: a,
            periods,
            initial,
            open: bin_of(bars.open[from], bin),
            close: bin_of(bars.close[to - 1], bin),
            period_secs: period,
        })
    }

    /// Periods per bin, for POC and value area.
    pub fn profile(&self) -> Profile {
        Profile {
            first: self.first,
            qty: self.periods.iter().map(|p| p.count_ones() as f64).collect(),
        }
    }

    /// `2^shift` bins merged: a row holds every period that traded in any of them.
    pub fn merged(&self, shift: u32) -> (i64, Vec<u128>) {
        let first = self.first >> shift;
        let last = (self.first + self.periods.len() as i64 - 1) >> shift;
        let mut out = vec![0u128; (last - first + 1) as usize];
        for (i, p) in self.periods.iter().enumerate() {
            out[(((self.first + i as i64) >> shift) - first) as usize] |= p;
        }
        (first, out)
    }

    /// Single prints: runs of bins only one period traded, inside the profile (the runs
    /// at its two ends are tails, not single prints).
    pub fn single_prints(&self) -> Vec<(i64, i64)> {
        let n = self.periods.len();
        let single = |i: usize| self.periods[i].count_ones() == 1;
        let mut out = Vec::new();
        let mut i = 0;
        while i < n {
            if !single(i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && single(i) {
                i += 1;
            }
            if start > 0 && i < n {
                out.push((self.first + start as i64, self.first + i as i64 - 1));
            }
        }
        out
    }

    /// A poor high (low): two or more periods stopped at the very top (bottom), so the
    /// auction may not have finished there.
    pub fn poor(&self) -> (bool, bool) {
        let two = |p: Option<&u128>| p.is_some_and(|p| p.count_ones() >= 2);
        (two(self.periods.last()), two(self.periods.first()))
    }

    /// The letter of a period: A–Z, then a–z, then around again.
    pub fn letter(period: u32) -> char {
        let i = (period % 52) as u8;
        (if i < 26 { b'A' + i } else { b'a' + i - 26 }) as char
    }
}

/// Where a session's POC and value area stood after each step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Developing {
    /// Bars up to (not including) this one are counted.
    pub to: usize,
    pub poc: i64,
    pub low: i64,
    pub high: i64,
}

/// Developing POC and value area of bars `[from, to)`, after each index in `steps`
/// (ascending, exclusive ends). A step never changes when later bars arrive.
pub fn developing(
    bars: &Bars,
    from: usize,
    steps: impl Iterator<Item = usize>,
    bin: f64,
    share: f64,
) -> Vec<Developing> {
    let mut p = Profile::default();
    let mut i = from;
    let mut out = Vec::new();
    for to in steps {
        while i < to.min(bars.len()) {
            p.add_range(bars.low[i], bars.high[i], bars.volume[i], bin);
            i += 1;
        }
        if let Some((poc, low, high)) = p.value_area(share) {
            out.push(Developing { to, poc, low, high });
        }
    }
    out
}

/// Groups of sessions whose POC no later session has traded through, as (group, POC
/// bin). The last group is still open and is left out.
pub fn naked_pocs(p: &ProfilePyramid, groups: &[(usize, usize)]) -> Vec<(usize, i64)> {
    let mut open: Vec<(usize, i64)> = Vec::new();
    for (g, &(a, b)) in groups.iter().enumerate() {
        for s in &p.sessions[a..b] {
            let (lo, hi) = (bin_of(s.low, p.bin), bin_of(s.high, p.bin));
            open.retain(|&(_, poc)| !(lo..=hi).contains(&poc));
        }
        if g + 1 < groups.len()
            && let Some(poc) = p.sessions_profile(a, b).poc()
        {
            open.push((g, poc));
        }
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic;

    fn close(a: &Profile, b: &Profile) {
        let (lo, hi) = (a.first.min(b.first), a.end().max(b.end()));
        let scale = a.total().max(1.0);
        for i in lo..hi {
            assert!(
                (a.at(i) - b.at(i)).abs() < 1e-9 * scale,
                "bin {i}: {} and {}",
                a.at(i),
                b.at(i)
            );
        }
    }

    /// Volume in a bin by the definition, one bar at a time.
    fn brute(bars: &Bars, from: usize, to: usize, bin: f64, i: i64) -> f64 {
        (from..to)
            .map(|k| {
                let (l, h, v) = (bars.low[k], bars.high[k], bars.volume[k]);
                let (a, b) = (i as f64 * bin, (i + 1) as f64 * bin);
                if bin_of(l, bin) == bin_of(h, bin) {
                    return if bin_of(l, bin) == i { v } else { 0.0 };
                }
                v * ((b.min(h) - a.max(l)).max(0.0)) / (h - l)
            })
            .sum()
    }

    #[test]
    fn a_bars_volume_is_spread_over_its_range() {
        let mut p = Profile::default();
        p.add_range(10.5, 12.5, 100.0, 1.0);
        assert_eq!((p.first, p.qty.clone()), (10, vec![25.0, 50.0, 25.0]));
        p.add_range(8.2, 8.2, 7.0, 1.0); // one price only
        assert_eq!(p.at(8), 7.0);
        p.add_range(f64::NAN, 9.0, 1.0, 1.0);
        p.add_range(1.0, 1e12, 1.0, 1.0); // absurd range: ignored
        assert_eq!(p.total(), 107.0);
        // A price on an edge belongs to the bin it starts.
        assert_eq!(bin_of(0.3, 0.1), 3);
    }

    #[test]
    fn value_area_takes_the_bigger_pair_first() {
        let p = Profile {
            first: 100,
            qty: vec![5.0, 5.0, 10.0, 30.0, 20.0, 15.0, 10.0, 5.0],
        };
        // POC 103 (30). Up pair 35 > down pair 15: 65. Then up 15 ≥ down 15: 80.
        assert_eq!(p.value_area(0.6), Some((103, 103, 105)));
        assert_eq!(p.value_area(0.7), Some((103, 103, 107)));
        assert_eq!(p.value_area(1.0), Some((103, 100, 107)));
        let flat = Profile {
            first: 0,
            qty: vec![1.0; 5],
        };
        assert_eq!(flat.poc(), Some(2));
        assert_eq!(Profile::default().value_area(0.7), None);
    }

    #[test]
    fn any_window_equals_a_brute_force_recount() {
        let bars = synthetic::intraday_minutes(20_000, 1000.0, 5);
        let bin = default_bin(&bars);
        let p = ProfilePyramid::new(&bars, bin, 19_800);
        assert!(p.levels.len() > 1);
        for (a, b) in [(0, 20_000), (137, 19_411), (375, 750), (400, 420), (9, 9)] {
            let got = p.range(&bars, a, b);
            for i in got.first - 1..=got.end() {
                let want = brute(&bars, a, b, bin, i);
                assert!((got.at(i) - want).abs() < 1e-6 * want.max(1.0), "{a}..{b}");
            }
        }
        // Merging rows for display loses nothing.
        let all = p.range(&bars, 0, 20_000);
        assert!((all.merged(3).total() - all.total()).abs() < 1e-6 * all.total());
    }

    #[test]
    fn live_updates_match_a_full_build() {
        let bars = synthetic::intraday_minutes(9_000, 500.0, 9);
        let cut = |n: usize| {
            let f = |c: &Vec<f64>| c[..n].to_vec();
            Bars::new(
                bars.time[..n].to_vec(),
                f(&bars.open),
                f(&bars.high),
                f(&bars.low),
                f(&bars.close),
                f(&bars.volume),
            )
            .unwrap()
        };
        let mut live = ProfilePyramid::new(&cut(100), 0.1, 19_800);
        for n in [101, 374, 375, 376, 6_100, 9_000] {
            live.update_from(&cut(n), live.sessions.last().unwrap().to - 1);
            let full = ProfilePyramid::new(&cut(n), 0.1, 19_800);
            assert_eq!(live.sessions, full.sessions);
            assert_eq!(live.levels.len(), full.levels.len());
            for (a, b) in live
                .levels
                .iter()
                .flatten()
                .zip(full.levels.iter().flatten())
            {
                close(a, b);
            }
        }
    }

    fn bars(rows: &[(i64, f64, f64, f64, f64)]) -> Bars {
        let mut b = Bars::default();
        for &(t, o, h, l, c) in rows {
            b.push(t * 60, o, h, l, c, 10.0);
        }
        b
    }

    #[test]
    fn market_profile_marks() {
        // Three half-hours: A 100–104, B 102–104, C 104–109.
        let b = bars(&[
            (0, 101.0, 104.5, 100.0, 103.0),
            (30, 103.0, 104.5, 102.0, 104.0),
            (60, 104.0, 109.5, 104.0, 108.0),
        ]);
        let t = Tpo::of_bars(&b, 0, 3, 1.0, 1800, 2).unwrap();
        let rows: Vec<String> = t
            .periods
            .iter()
            .map(|p| {
                (0..3)
                    .filter(|i| p >> i & 1 == 1)
                    .map(Tpo::letter)
                    .collect()
            })
            .collect();
        assert_eq!(rows, ["A", "A", "AB", "AB", "ABC", "C", "C", "C", "C", "C"]);
        assert_eq!((t.initial, t.open, t.close), ((100, 104), 101, 108));
        assert_eq!(t.profile().poc(), Some(104));
        assert_eq!(t.poor(), (false, false));
        assert_eq!(t.single_prints(), vec![]); // both runs reach an end
        assert_eq!(t.merged(1).1[2], 0b111);
        assert_eq!(Tpo::letter(26), 'a');
        // A period in between trades higher: the gap it leaves is single prints.
        let b = bars(&[
            (0, 100.0, 101.5, 100.0, 101.0),
            (30, 101.0, 106.5, 100.0, 106.0),
            (60, 106.0, 106.5, 105.0, 106.0),
        ]);
        let t = Tpo::of_bars(&b, 0, 3, 1.0, 1800, 2).unwrap();
        assert_eq!(t.single_prints(), vec![(102, 104)]);
        assert_eq!(t.poor(), (true, true));
    }

    #[test]
    fn tpo_from_minutes_equals_tpo_from_every_trade() {
        // "Trades": four prices a minute; the minute bars hold their range.
        let mut ticks = Bars::default();
        let mut minutes = Bars::default();
        let mut p = 100.0;
        for m in 0..375i64 {
            let mut row = [0.0; 4];
            for (k, r) in row.iter_mut().enumerate() {
                p += (((m * 7 + k as i64 * 13) % 11) as f64 - 5.0) * 0.05;
                *r = p;
                ticks.push(m * 60 + k as i64 * 15, p, p, p, p, 1.0);
            }
            let (lo, hi) = row
                .iter()
                .fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
            minutes.push(m * 60, row[0], hi, lo, row[3], 4.0);
        }
        let a = Tpo::of_bars(&minutes, 0, 375, 0.5, 1800, 2).unwrap();
        let b = Tpo::of_bars(&ticks, 0, 1500, 0.5, 1800, 2).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn developing_values_never_change_later() {
        let b = synthetic::intraday_minutes(375, 1000.0, 3);
        let all = developing(&b, 0, 1..=375, 0.2, 0.7);
        assert_eq!(all[..200], developing(&b, 0, 1..=200, 0.2, 0.7));
        let last = Profile::of_bars(&b, 0, 375, 0.2).value_area(0.7).unwrap();
        let d = all.last().unwrap();
        assert_eq!((d.poc, d.low, d.high), last);
    }

    #[test]
    fn a_poc_is_naked_until_traded() {
        let day = 1440;
        let b = bars(&[
            (0, 100.0, 100.5, 100.0, 100.0),
            (day, 105.0, 105.5, 105.0, 105.0),     // gaps over 100
            (2 * day, 103.0, 105.5, 103.0, 104.0), // trades 105
            (3 * day, 110.0, 110.5, 110.0, 110.0),
        ]);
        let p = ProfilePyramid::new(&b, 1.0, 0);
        let groups = p.groups(Group::Day);
        let got = naked_pocs(&p, &groups);
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [0, 2]);
        assert_eq!(got[0].1, 100);
    }

    #[test]
    fn groups_follow_the_calendar() {
        let mut b = Bars::default();
        for d in 0..60 {
            b.push(d * 86_400, 1.0, 1.0, 1.0, 1.0, 1.0);
        }
        let p = ProfilePyramid::new(&b, 1.0, 0);
        // 1970-01-01 is a Thursday: the first week has four days.
        assert_eq!(p.groups(Group::Week)[..2], [(0, 4), (4, 11)]);
        assert_eq!(p.groups(Group::Month), [(0, 31), (31, 59), (59, 60)]);
    }
}
