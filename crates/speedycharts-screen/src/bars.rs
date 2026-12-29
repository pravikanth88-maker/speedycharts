//! A stored series as a chart shows it: adjusted for splits, in the timeframe asked for.
//!
//! These are the app's own rules (`packages/app/src/series.ts` and `timeframe.ts`), so that
//! a match is a match on the chart too. Change them together.

use speedycharts_model::Bars;
use speedycharts_model::time::{civil_from_days, days_from_civil};

const DAY: i64 = 86_400;

/// Split and bonus ratios (new price / old price).
const RATIOS: [f64; 9] = [
    1.0 / 2.0,
    1.0 / 3.0,
    1.0 / 4.0,
    1.0 / 5.0,
    1.0 / 10.0,
    2.0 / 3.0,
    2.0,
    5.0,
    10.0,
];
const TOLERANCE: f64 = 0.03;

/// Scale the bars before each split so the series runs through it; volume the other way.
pub fn adjust_splits(b: &mut Bars) {
    let mut splits = Vec::new();
    for i in 1..b.len() {
        let prev = b.close[i - 1];
        if prev.is_nan() || prev <= 0.0 {
            continue;
        }
        // The open must jump, and the day must stay there: a bad open alone is not a split.
        let jump = b.open[i] / prev;
        if jump > 0.72 && jump < 1.8 {
            continue;
        }
        let hit = RATIOS.iter().find(|&&r| {
            (jump / r - 1.0).abs() < TOLERANCE && (b.close[i] / prev / r - 1.0).abs() < 0.2
        });
        if let Some(&r) = hit {
            splits.push((i, r));
        }
    }
    let mut mul = 1.0;
    for k in (0..splits.len()).rev() {
        let (end, ratio) = splits[k];
        mul *= ratio;
        let from = if k > 0 { splits[k - 1].0 } else { 0 };
        for i in from..end {
            for c in [&mut b.open, &mut b.high, &mut b.low, &mut b.close] {
                c[i] *= mul;
            }
            b.volume[i] /= mul;
        }
    }
}

/// Seconds in a timeframe ("15m", "1d"); months are about 30.44 days, for ordering only.
pub fn seconds(tf: &str) -> Option<i64> {
    let unit = tf.chars().last()?;
    let n: i64 = tf[..tf.len() - unit.len_utf8()]
        .parse()
        .ok()
        .filter(|n| (1..100_000).contains(n))?;
    Some(
        n * match unit {
            's' => 1,
            'm' => 60,
            'h' | 'H' => 3600,
            'd' | 'D' => DAY,
            'w' | 'W' => 7 * DAY,
            'M' => 2_630_016,
            _ => return None,
        },
    )
}

/// Bars of `target`, built from shorter ones. Intraday bars count from the session's open
/// (09:15 on Indian exchanges), weeks start on Monday, and days and longer are stamped
/// 00:00 UTC of their local date.
pub fn resample(b: &Bars, target: &str, utc_offset: i64, exchange: &str) -> Option<Bars> {
    let secs = seconds(target)?;
    let indian = ["NSE", "BSE", "NFO", "BFO", "CDS", "INDICES"];
    let open = if indian.contains(&exchange.to_ascii_uppercase().as_str()) {
        9 * 3600 + 15 * 60
    } else {
        0
    };
    let start = |t: i64| {
        let local = t + utc_offset;
        let day = local.div_euclid(DAY);
        if secs < DAY {
            let sod = local - day * DAY;
            let anchor = if sod >= open { open } else { 0 };
            return day * DAY + anchor + (sod - anchor) / secs * secs - utc_offset;
        }
        if target.ends_with('M') {
            let d = civil_from_days(day);
            return days_from_civil(d.year, d.month, 1) * DAY;
        }
        if secs >= 7 * DAY {
            // 1970-01-01 was a Thursday: Monday is 3 days before it.
            return (day - (day + 3).rem_euclid(7)) * DAY;
        }
        day * DAY
    };
    let mut out = Bars::default();
    for i in 0..b.len() {
        let s = start(b.time[i]);
        if out.time.last() == Some(&s) {
            let n = out.len() - 1;
            out.high[n] = out.high[n].max(b.high[i]);
            out.low[n] = out.low[n].min(b.low[i]);
            out.close[n] = b.close[i];
            out.volume[n] += b.volume[i];
        } else {
            out.push(s, b.open[i], b.high[i], b.low[i], b.close[i], b.volume[i]);
        }
    }
    Some(out)
}
