//! Synthetic OHLCV data for demos, tests and benchmarks: a random walk on trading
//! days with occasional gaps and volume that rises with volatility.

use crate::bars::Bars;

/// Small deterministic PRNG (SplitMix64), so datasets are reproducible from a seed.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Standard normal (Box-Muller).
    fn normal(&mut self) -> f64 {
        let u1 = self.uniform().max(1e-12);
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

/// `n` daily bars (weekdays only) starting 2000-01-03, from `start_price`.
pub fn daily(n: usize, start_price: f64, seed: u64) -> Bars {
    let mut rng = Rng(seed);
    let mut b = Bars::default();
    let mut t: i64 = 946_857_600; // 2000-01-03, a Monday
    let start = start_price.max(0.01);
    let mut close = start;
    let mut vol = 0.015;
    for _ in 0..n {
        // Volatility clusters: mean-reverting log-volatility.
        vol = (vol * (0.25 * rng.normal()).exp()).clamp(0.005, 0.06) * 0.97 + 0.015 * 0.03;
        let gap = if rng.uniform() < 0.03 {
            rng.normal() * vol * 3.0
        } else {
            0.0
        };
        let open = close * (1.0 + gap + rng.normal() * vol * 0.2);
        // Slight upward drift, pulled back towards the start price so that long series
        // (a million bars) neither vanish nor explode.
        let drift = 0.0003 - 0.0004 * (open / start).ln();
        let c = open * (1.0 + drift + rng.normal() * vol);
        let high = open.max(c) * (1.0 + rng.uniform() * vol * 0.8);
        let low = open.min(c) * (1.0 - rng.uniform() * vol * 0.8);
        let volume = (1e6 * (1.0 + 40.0 * vol) * (0.5 + rng.uniform())).round();
        b.time.push(t);
        b.open.push(open);
        b.high.push(high);
        b.low.push(low);
        b.close.push(c);
        b.volume.push(volume);
        close = c;
        // Next weekday.
        t += 86_400;
        let weekday = (t / 86_400 + 4).rem_euclid(7); // 0 = Sunday
        if weekday == 6 {
            t += 2 * 86_400;
        } else if weekday == 0 {
            t += 86_400;
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_and_reproducible() {
        let a = daily(200_000, 100.0, 7);
        let b = daily(200_000, 100.0, 7);
        assert_eq!(a.close, b.close);
        assert!(
            Bars::new(
                a.time.clone(),
                a.open.clone(),
                a.high.clone(),
                a.low.clone(),
                a.close.clone(),
                a.volume.clone()
            )
            .is_ok()
        );
        for i in 0..a.len() {
            assert!(
                a.low[i] <= a.open[i].min(a.close[i]) && a.high[i] >= a.open[i].max(a.close[i])
            );
            let wd = (a.time[i] / 86_400 + 4).rem_euclid(7);
            assert!(
                a.close[i] > 1.0 && a.close[i] < 100_000.0,
                "bar {i} close {}",
                a.close[i]
            );
            assert!((1..=5).contains(&wd), "bar {i} on weekday {wd}");
        }
    }
}
