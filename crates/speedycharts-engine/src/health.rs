//! Data health: gaps and suspect bars, marked on the chart (ROADMAP M6).
//!
//! One pass over the bars, cheap enough for a million of them; live updates rescan
//! only the newest bars.
//! - **Gap**: bars missing where the trading calendar (inferred from the bars, see
//!   [`TimeAxis`]) expects some. Exchange holidays aren't known, so a daily gap counts
//!   only from three missing trading days.
//! - **Broken bar**: high below open or close, low above them, or a price that isn't
//!   positive.
//! - **Likely split or bonus**: a jump between two bars close to a common split or
//!   bonus ratio (1:2, 1:5, 1:10, bonus 1:1, …), as unadjusted history shows them.
//! - **Outlier**: a move far beyond the series' recent typical move.

use speedycharts_draw::TimeAxis;
use speedycharts_draw::time::Step;
use speedycharts_model::Bars;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IssueKind {
    /// `missing` bars the calendar expects before this bar.
    Gap {
        missing: u32,
    },
    Broken,
    /// Price ratio to the previous bar, e.g. 0.5 for a 1:2 split.
    Split {
        ratio: f64,
    },
    /// Move from the previous close, as a fraction.
    Outlier {
        change: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Issue {
    pub index: usize,
    pub kind: IssueKind,
}

impl Issue {
    pub fn text(&self) -> String {
        match self.kind {
            IssueKind::Gap { missing } => format!(
                "Gap: {missing} bar{} missing before this one",
                if missing == 1 { "" } else { "s" }
            ),
            IssueKind::Broken => "Broken bar: high/low don't contain open and close".into(),
            IssueKind::Split { ratio } => format!(
                "Price jumped ×{} from the last bar: likely an unadjusted split or bonus",
                ratio_text(ratio)
            ),
            IssueKind::Outlier { change } => {
                format!("Unusual move: {:+.1}% (check the data)", change * 100.0)
            }
        }
    }
}

fn ratio_text(r: f64) -> String {
    if r < 1.0 {
        format!("1/{}", trim(1.0 / r))
    } else {
        trim(r)
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Split and bonus ratios (new price / old price) checked for jumps.
const RATIOS: &[f64] = &[
    1.0 / 2.0,  // 1:2 split, or 1:1 bonus
    1.0 / 3.0,  // 1:3 split, or 2:1 bonus
    1.0 / 4.0,  // 1:4 split, or 3:1 bonus
    1.0 / 5.0,  // 1:5 split, or 4:1 bonus
    1.0 / 10.0, // 1:10 split
    2.0 / 3.0,  // 1:2 bonus
    4.0 / 5.0,  // 1:4 bonus
    2.0,        // 2:1 consolidation
    5.0,
    10.0,
];
const RATIO_TOL: f64 = 0.03;
/// Below this move a ratio is not checked (1:4 bonus is the smallest jump, 20%).
const SPLIT_MIN_MOVE: f64 = 0.18;
const OUTLIER_FACTOR: f64 = 12.0;
const OUTLIER_FLOOR: f64 = 0.08;
const WARM_UP: usize = 30;
/// How far back the typical move is rebuilt when rescanning from the middle.
const LOOKBACK: usize = 300;

/// Issues at bars `from..`, in order. Bars before `from` only warm up the typical move.
pub fn scan(bars: &Bars, axis: &TimeAxis, from: usize) -> Vec<Issue> {
    let n = bars.len();
    let mut out = Vec::new();
    let start = from.saturating_sub(LOOKBACK);
    // Exponentially weighted typical |log return|.
    let mut typical = 0.0f64;
    let mut seen = 0usize;
    for i in start..n {
        let (o, h, l, c) = (bars.open[i], bars.high[i], bars.low[i], bars.close[i]);
        let report = i >= from;
        let broken = !(o > 0.0 && h > 0.0 && l > 0.0 && c > 0.0)
            || !(o.is_finite() && h.is_finite() && l.is_finite() && c.is_finite())
            || h < o.max(c) * (1.0 - 1e-9)
            || l > o.min(c) * (1.0 + 1e-9);
        if report && broken {
            out.push(Issue {
                index: i,
                kind: IssueKind::Broken,
            });
        }
        if i == 0 {
            continue;
        }
        if report && let Some(missing) = missing_before(axis, bars.time[i - 1], bars.time[i]) {
            out.push(Issue {
                index: i,
                kind: IssueKind::Gap { missing },
            });
        }
        let prev = bars.close[i - 1];
        if broken || prev.is_nan() || prev <= 0.0 {
            continue;
        }
        // A split shows between the last close and the next open (or close).
        let jump = [o / prev, c / prev]
            .into_iter()
            .filter(|r| (r.ln()).abs() > (1.0 + SPLIT_MIN_MOVE).ln())
            .find_map(|r| {
                RATIOS
                    .iter()
                    .find(|&&k| (r / k - 1.0).abs() < RATIO_TOL)
                    .copied()
            });
        let ret = (c / prev).ln();
        if let Some(ratio) = jump {
            if report {
                out.push(Issue {
                    index: i,
                    kind: IssueKind::Split { ratio },
                });
            }
            continue; // not part of the typical move
        }
        let limit = (typical * OUTLIER_FACTOR).max(OUTLIER_FLOOR.ln_1p());
        if seen >= WARM_UP && ret.abs() > limit {
            if report {
                out.push(Issue {
                    index: i,
                    kind: IssueKind::Outlier {
                        change: ret.exp() - 1.0,
                    },
                });
            }
            // Count it only up to the limit, so one outlier doesn't hide the next.
            typical = 0.97 * typical + 0.03 * limit;
        } else {
            typical = if seen == 0 {
                ret.abs()
            } else {
                0.97 * typical + 0.03 * ret.abs()
            };
        }
        seen += 1;
    }
    out
}

/// Bars the calendar expects between `a` and `b` (exclusive), if that's a gap worth
/// marking.
fn missing_before(axis: &TimeAxis, a: i64, b: i64) -> Option<u32> {
    if b <= a {
        return None;
    }
    let mut t = axis.next(a);
    let mut missing = 0u32;
    while t < b && missing < 100_000 {
        missing += 1;
        let nt = axis.next(t);
        if nt <= t {
            break;
        }
        t = nt;
    }
    let worth = match axis.step {
        // Exchange holidays are one or two days; three in a row is a gap.
        Step::Days(_) => missing >= 3,
        Step::Weeks(_) | Step::Months(_) => missing >= 2,
        Step::Intraday(s) => {
            let per_day = ((axis.close - axis.open) / s.max(1)).max(1) as u32;
            // A few bars inside a session, or three whole trading days.
            (missing >= 3 && missing < per_day) || missing >= 3 * per_day
        }
    };
    worth.then_some(missing)
}

/// Issues of a series, kept up to date as bars arrive.
#[derive(Default)]
pub struct Health {
    pub on: bool,
    pub issues: Vec<Issue>,
    /// What the issues were computed for: bar count, first and last time, last close.
    key: (usize, i64, i64, u64),
}

impl Health {
    /// Recompute for `bars` if they changed: fully, or from the newest bars when only
    /// the tail moved (live data).
    pub fn update(&mut self, bars: &Bars, axis: &TimeAxis) {
        let n = bars.len();
        if n == 0 {
            self.issues.clear();
            self.key = (0, 0, 0, 0);
            return;
        }
        let key = (
            n,
            bars.time[0],
            bars.time[n - 1],
            bars.close[n - 1].to_bits(),
        );
        if key == self.key {
            return;
        }
        let (old_n, old_first, ..) = self.key;
        let from = if old_n > 0 && old_first == key.1 && n >= old_n && n - old_n < 1000 {
            old_n.saturating_sub(1)
        } else {
            0
        };
        self.issues.retain(|i| i.index < from);
        self.issues.extend(scan(bars, axis, from));
        self.key = key;
    }

    /// Issues at bar `i`.
    pub fn at(&self, i: usize) -> impl Iterator<Item = &Issue> {
        let s = self.issues.partition_point(|x| x.index < i);
        self.issues[s..].iter().take_while(move |x| x.index == i)
    }

    /// Issues at bars `from..to`.
    pub fn range(&self, from: usize, to: usize) -> &[Issue] {
        let a = self.issues.partition_point(|x| x.index < from);
        let b = self.issues.partition_point(|x| x.index < to);
        &self.issues[a..b]
    }

    /// (gaps, suspect bars).
    pub fn counts(&self) -> (usize, usize) {
        let gaps = self
            .issues
            .iter()
            .filter(|i| matches!(i.kind, IssueKind::Gap { .. }))
            .count();
        (gaps, self.issues.len() - gaps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;
    const IST: i64 = 19_800;
    // Monday 2026-12-14 00:00 UTC.
    const MON: i64 = 1_797_206_400;

    fn weekdays(n: usize) -> Vec<i64> {
        (0..)
            .map(|d| MON - 4000 * DAY + d * DAY)
            .filter(|t| ((t + IST).div_euclid(DAY) + 3).rem_euclid(7) < 5)
            .take(n)
            .collect()
    }

    fn bars(times: &[i64], closes: &[f64]) -> Bars {
        let mut b = Bars::default();
        for (i, (&t, &c)) in times.iter().zip(closes).enumerate() {
            let o = if i == 0 { c } else { closes[i - 1] };
            b.push(t, o, o.max(c) * 1.002, o.min(c) * 0.998, c, 1000.0);
        }
        b
    }

    fn wiggle(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| 100.0 * (1.0 + 0.01 * ((i as f64) * 0.7).sin()))
            .collect()
    }

    #[test]
    fn clean_series_has_no_issues() {
        let t = weekdays(400);
        let b = bars(&t, &wiggle(400));
        let axis = TimeAxis::infer(&b.time, IST);
        assert_eq!(scan(&b, &axis, 0), vec![]);
    }

    #[test]
    fn finds_gaps_but_not_holidays() {
        let mut t = weekdays(400);
        t.remove(100); // one missing day: a holiday
        t.drain(200..205); // a week missing
        let n = t.len();
        let b = bars(&t, &wiggle(n));
        let axis = TimeAxis::infer(&b.time, IST);
        let issues = scan(&b, &axis, 0);
        assert_eq!(
            issues,
            vec![Issue {
                index: 200,
                kind: IssueKind::Gap { missing: 5 }
            }]
        );
    }

    #[test]
    fn finds_splits_outliers_and_broken_bars() {
        let t = weekdays(400);
        let mut c = wiggle(400);
        for v in &mut c[150..] {
            *v *= 0.2; // 1:5 split, unadjusted
        }
        c[300] *= 1.25; // an outlier, back the next day
        let mut b = bars(&t, &c);
        b.high[350] = b.low[350] * 0.9; // broken
        let axis = TimeAxis::infer(&b.time, IST);
        let issues = scan(&b, &axis, 0);
        let kinds: Vec<_> = issues.iter().map(|i| (i.index, i.kind)).collect();
        assert!(
            matches!(kinds[0], (150, IssueKind::Split { ratio }) if (ratio - 0.2).abs() < 1e-9),
            "{kinds:?}"
        );
        assert!(
            matches!(kinds[1], (300, IssueKind::Outlier { change }) if change > 0.2),
            "{kinds:?}"
        );
        assert!(kinds.contains(&(350, IssueKind::Broken)), "{kinds:?}");
        assert!(issues[0].text().contains("1/5"));
    }

    #[test]
    fn live_updates_rescan_only_the_tail_and_match_a_full_scan() {
        let t = weekdays(600);
        let mut c = wiggle(600);
        c[580] *= 1.3;
        let b = bars(&t, &c);
        let mut h = Health::default();
        let mut part = Bars::default();
        for i in 0..600 {
            part.push(b.time[i], b.open[i], b.high[i], b.low[i], b.close[i], 1.0);
            let axis = TimeAxis::infer(&part.time, IST);
            h.update(&part, &axis);
        }
        let axis = TimeAxis::infer(&b.time, IST);
        assert_eq!(h.issues, scan(&b, &axis, 0));
        assert_eq!(h.counts(), (0, h.issues.len()));
        assert_eq!(h.at(580).count(), 1);
    }
}
