//! Every indicator at its default settings and every candlestick pattern over the same
//! made-up bars, as JSON, for `scripts/check_indicators.py` to compare with other
//! implementations. With `rough`, only the patterns, over many more bars that gap, repeat
//! prices and change pace, so that the rare patterns turn up as well.

use speedycharts_model::{Bars, synthetic};
use speedycharts_ta::{batch, catalog, create, patterns};

fn column(v: &[f64]) -> String {
    let cells: Vec<String> = v
        .iter()
        .map(|x| {
            if x.is_finite() {
                format!("{x}")
            } else {
                "null".into()
            }
        })
        .collect();
    format!("[{}]", cells.join(","))
}

/// Candles in whole ticks: mostly runs of like candles, with bodies and shadows from none
/// to long, and opens that often gap or repeat a price of the candle before.
fn rough(n: usize) -> Bars {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |n: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as i64 % n
    };
    let mut bars = Bars::default();
    let (mut open, mut close, mut side) = (5000, 5000, 1);
    let mut base = 0;
    for i in 0..n {
        let size = |r: i64, x: i64| [0, 1, 2 + x % 4, 6 + x % 10, 18 + x % 30][r as usize];
        let start = match below(6) {
            0 => close,
            1 => open,
            2 => (open + close) / 2,
            3 => close + side * size(below(5), below(100)),
            4 => close - side * size(below(5), below(100)),
            _ => close + below(9) - 4,
        };
        if below(3) == 0 {
            side = -side;
        }
        // Keeps the price in a range without a visible wall.
        if !(2000..=9000).contains(&start) {
            side = if start < 2000 { 1 } else { -1 };
        }
        let mut start = start;
        let mut end = start + side * size(below(5), below(100));
        let mut up = size(below(5), below(100));
        let mut down = size(below(5), below(100));
        // A mat hold, or nearly one, is too rare to wait for.
        let step = i % 40;
        if step == 0 {
            base = start;
        }
        if let Some((o, c)) = [(0, 40), (46, 43), (41, 38), (36, 33), (35, 60)].get(step) {
            (start, end) = (base + o + below(5) - 2, base + c + below(5) - 2);
            (up, down) = (below(4), below(4));
        }
        (open, close) = (start, end);
        bars.time.push(i as i64 * 86_400);
        bars.open.push(open as f64);
        bars.high.push((open.max(close) + up) as f64);
        bars.low.push((open.min(close) - down) as f64);
        bars.close.push(close as f64);
        bars.volume.push(1.0);
    }
    bars
}

fn main() {
    let only_patterns = std::env::args().nth(1).as_deref() == Some("rough");
    let bars = if only_patterns {
        rough(400_000)
    } else {
        synthetic::daily(1500, 100.0, 11)
    };
    let time: Vec<f64> = bars.time.iter().map(|&t| t as f64).collect();
    let mut parts: Vec<String> = [
        ("time", &time),
        ("open", &bars.open),
        ("high", &bars.high),
        ("low", &bars.low),
        ("close", &bars.close),
        ("volume", &bars.volume),
    ]
    .iter()
    .map(|(n, c)| format!("\"{n}\":{}", column(c)))
    .collect();
    let mut studies = Vec::new();
    for d in catalog().iter().filter(|_| !only_patterns) {
        let cols = batch(create(d.id, &[]).expect("a catalogue entry"), &bars);
        let cols: Vec<String> = cols.iter().map(|c| column(c)).collect();
        studies.push(format!("\"{}\":[{}]", d.id, cols.join(",")));
    }
    parts.push(format!("\"indicators\":{{{}}}", studies.join(",")));
    let mut found = Vec::new();
    for k in patterns::KINDS {
        let p = patterns::Pattern::new(k.id).expect("a listed kind");
        found.push(format!(
            "\"{}\":{}",
            k.id,
            column(&batch(Box::new(p), &bars)[0])
        ));
    }
    parts.push(format!("\"patterns\":{{{}}}", found.join(",")));
    println!("{{{}}}", parts.join(","));
}
