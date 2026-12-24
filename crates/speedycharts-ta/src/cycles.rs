//! Cycle indicators after John Ehlers ("Rocket Science for Traders"): the length and phase
//! of the market's dominant cycle, measured with a Hilbert transform, and MAMA, the average
//! that follows them. The arithmetic matches TA-Lib's `HT_*` functions and `MAMA`.
//!
//! All of them remember every earlier bar a little, so their first hundred or so values
//! still depend on where the data starts.

use crate::{Bar, Indicator};
use std::f64::consts::PI;

const DEG: f64 = 180.0 / PI;
/// Bars before the first value, as in TA-Lib.
const SHORT: usize = 32;
const LONG: usize = 63;
/// The longest cycle, in bars.
const MAX_CYCLE: usize = 50;

/// The last values of a line, newest first.
#[derive(Clone, Copy, Default)]
struct Past([f64; 7]);

impl Past {
    fn push(&mut self, x: f64) {
        self.0.copy_within(0..6, 1);
        self.0[0] = x;
    }
    /// Shifts every cycle by a quarter; `gain` corrects for the cycle's length.
    fn hilbert(&self, gain: f64) -> f64 {
        let v = &self.0;
        (0.0962 * (v[0] - v[6]) + 0.5769 * (v[2] - v[4])) * gain
    }
}

/// The dominant cycle, bar by bar.
#[derive(Clone, Default)]
struct Cycle {
    prices: Past,
    smooth: Past,
    detrender: Past,
    i1: Past,
    q1: Past,
    i2: f64,
    q2: f64,
    re: f64,
    im: f64,
    period: f64,
    smooth_period: f64,
}

impl Cycle {
    /// The two parts of the cycle (in phase, and a quarter behind).
    fn next(&mut self, price: f64) -> (f64, f64) {
        self.prices.push(price);
        let p = &self.prices.0;
        self.smooth
            .push((4.0 * p[0] + 3.0 * p[1] + 2.0 * p[2] + p[3]) / 10.0);
        let gain = 0.075 * self.period + 0.54;
        self.detrender.push(self.smooth.hilbert(gain));
        let q1 = self.detrender.hilbert(gain);
        let i1 = self.detrender.0[3];
        self.q1.push(q1);
        self.i1.push(i1);
        let (ji, jq) = (self.i1.hilbert(gain), self.q1.hilbert(gain));
        let i2 = 0.2 * (i1 - jq) + 0.8 * self.i2;
        let q2 = 0.2 * (q1 + ji) + 0.8 * self.q2;
        self.re = 0.2 * (i2 * self.i2 + q2 * self.q2) + 0.8 * self.re;
        self.im = 0.2 * (i2 * self.q2 - q2 * self.i2) + 0.8 * self.im;
        (self.i2, self.q2) = (i2, q2);
        let before = self.period;
        if self.re != 0.0 && self.im != 0.0 {
            self.period = 360.0 / ((self.im / self.re).atan() * DEG);
        }
        self.period = self
            .period
            .min(1.5 * before)
            .max(0.67 * before)
            .clamp(6.0, MAX_CYCLE as f64);
        self.period = 0.2 * self.period + 0.8 * before;
        self.smooth_period = 0.33 * self.period + 0.67 * self.smooth_period;
        (i1, q1)
    }
}

/// What to show of the cycle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Show {
    Period,
    Phase,
    Phasor,
    Sine,
    Trendline,
    TrendMode,
}

#[derive(Clone)]
pub struct Hilbert {
    show: Show,
    cycle: Cycle,
    /// The last closes and smoothed closes, newest at `at`.
    closes: [f64; MAX_CYCLE],
    smooths: [f64; MAX_CYCLE],
    at: usize,
    seen: usize,
    phase: f64,
    sine: (f64, f64),
    /// The mean over one cycle, for the last three bars.
    means: [f64; 3],
    /// Bars since the sine lines crossed.
    since: u32,
}

impl Hilbert {
    pub fn new(id: &str) -> Option<Self> {
        let show = match id {
            "ht_dcperiod" => Show::Period,
            "ht_dcphase" => Show::Phase,
            "ht_phasor" => Show::Phasor,
            "ht_sine" => Show::Sine,
            "ht_trendline" => Show::Trendline,
            "ht_trendmode" => Show::TrendMode,
            _ => return None,
        };
        Some(Self {
            show,
            cycle: Cycle::default(),
            closes: [0.0; MAX_CYCLE],
            smooths: [0.0; MAX_CYCLE],
            at: 0,
            seen: 0,
            phase: 0.0,
            sine: (0.0, 0.0),
            means: [0.0; 3],
            since: 0,
        })
    }
}

impl Indicator for Hilbert {
    fn outputs(&self) -> usize {
        match self.show {
            Show::Phasor | Show::Sine => 2,
            _ => 1,
        }
    }

    fn warmup(&self) -> usize {
        match self.show {
            Show::Period | Show::Phasor => SHORT,
            _ => LONG,
        }
    }

    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        if self.seen == 0 {
            // As if the price had been there all along.
            self.cycle.prices = Past([bar.close; 7]);
            self.cycle.smooth = self.cycle.prices;
            self.closes = [bar.close; MAX_CYCLE];
            self.smooths = self.closes;
            self.means = [bar.close; 3];
        }
        let (i1, q1) = self.cycle.next(bar.close);
        self.at = (self.at + 1) % MAX_CYCLE;
        self.closes[self.at] = bar.close;
        let smooth = self.cycle.smooth.0[0];
        self.smooths[self.at] = smooth;
        self.seen += 1;

        let sp = self.cycle.smooth_period;
        let n = ((sp + 0.5) as usize).min(MAX_CYCLE);
        let back = |k: usize| (self.at + MAX_CYCLE - k) % MAX_CYCLE;
        // Where in its cycle the price is: how well sine and cosine fit it.
        let (mut real, mut imag) = (0.0, 0.0);
        for k in 0..n {
            let (s, c) = (k as f64 * 2.0 * PI / n as f64).sin_cos();
            real += s * self.smooths[back(k)];
            imag += c * self.smooths[back(k)];
        }
        let before = self.phase;
        let mut phase = before;
        if imag != 0.0 {
            phase = (real / imag).atan() * DEG;
        }
        phase += 90.0;
        if sp > 0.0 {
            // The smoothing's own delay of one bar.
            phase += 360.0 / sp;
        }
        if imag < 0.0 {
            phase += 180.0;
        }
        if phase > 315.0 {
            phase -= 360.0;
        }
        self.phase = phase;
        let was = self.sine;
        self.sine = ((phase / DEG).sin(), ((phase + 45.0) / DEG).sin());

        // The mean over one cycle has no cycle left in it.
        let mean = if n > 0 {
            (0..n).map(|k| self.closes[back(k)]).sum::<f64>() / n as f64
        } else {
            bar.close
        };
        let m = &mut self.means;
        let trendline = (4.0 * mean + 3.0 * m[0] + 2.0 * m[1] + m[2]) / 10.0;
        *m = [mean, m[0], m[1]];

        let mut trend = true;
        let (now, lead) = self.sine;
        if (now > lead && was.0 <= was.1) || (now < lead && was.0 >= was.1) {
            self.since = 0;
            trend = false;
        }
        self.since += 1;
        if f64::from(self.since) < 0.5 * sp {
            trend = false;
        }
        let turned = phase - before;
        if sp != 0.0 && turned > 0.67 * 360.0 / sp && turned < 1.5 * 360.0 / sp {
            trend = false;
        }
        if trendline != 0.0 && ((smooth - trendline) / trendline).abs() >= 0.015 {
            trend = true;
        }

        if self.seen <= self.warmup() {
            out.fill(f64::NAN);
            return;
        }
        match self.show {
            Show::Period => out[0] = sp,
            Show::Phase => out[0] = phase,
            Show::Phasor => (out[0], out[1]) = (i1, q1),
            Show::Sine => (out[0], out[1]) = self.sine,
            Show::Trendline => out[0] = trendline,
            Show::TrendMode => out[0] = f64::from(u8::from(trend)),
        }
    }

    fn boxed_clone(&self) -> Box<dyn Indicator> {
        Box::new(self.clone())
    }
}

/// MESA adaptive moving average, and the slower average that follows it.
#[derive(Clone)]
pub struct Mama {
    fast: f64,
    slow: f64,
    cycle: Cycle,
    phase: f64,
    mama: f64,
    fama: f64,
    seen: usize,
}

impl Mama {
    pub fn new(fast: f64, slow: f64) -> Self {
        Self {
            fast,
            slow: slow.min(fast),
            cycle: Cycle::default(),
            phase: 0.0,
            mama: 0.0,
            fama: 0.0,
            seen: 0,
        }
    }
}

impl Indicator for Mama {
    fn outputs(&self) -> usize {
        2
    }
    fn warmup(&self) -> usize {
        SHORT
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        if self.seen == 0 {
            self.cycle.prices = Past([bar.close; 7]);
            self.cycle.smooth = self.cycle.prices;
            (self.mama, self.fama) = (bar.close, bar.close);
        }
        self.seen += 1;
        let (i1, q1) = self.cycle.next(bar.close);
        let phase = if i1 != 0.0 {
            (q1 / i1).atan() * DEG
        } else {
            0.0
        };
        // The faster the phase turns, the slower it follows.
        let turned = (self.phase - phase).max(1.0);
        self.phase = phase;
        let alpha = (self.fast / turned).max(self.slow);
        self.mama += alpha * (bar.close - self.mama);
        self.fama += 0.5 * alpha * (self.mama - self.fama);
        if self.seen <= SHORT {
            out.fill(f64::NAN);
        } else {
            (out[0], out[1]) = (self.mama, self.fama);
        }
    }
    fn boxed_clone(&self) -> Box<dyn Indicator> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch;
    use speedycharts_model::Bars;

    fn wave(period: f64) -> Bars {
        let mut b = Bars::default();
        for i in 0..600 {
            let c = 100.0 + 5.0 * (i as f64 * 2.0 * PI / period).sin();
            b.push(i * 60, c, c, c, c, 1.0);
        }
        b
    }

    #[test]
    fn finds_the_length_of_a_plain_wave() {
        for period in [12.0, 20.0, 30.0] {
            let v = batch(
                Box::new(Hilbert::new("ht_dcperiod").unwrap()),
                &wave(period),
            );
            let last = v[0][599];
            assert!((last - period).abs() < period * 0.06, "{period}: {last}");
        }
    }

    #[test]
    fn the_sine_follows_the_wave_and_the_trendline_is_its_middle() {
        let b = wave(20.0);
        let s = batch(Box::new(Hilbert::new("ht_sine").unwrap()), &b);
        let t = batch(Box::new(Hilbert::new("ht_trendline").unwrap()), &b);
        for i in 400..600 {
            let want = (b.close[i] - 100.0) / 5.0;
            assert!((s[0][i] - want).abs() < 0.35, "{i}: {} {want}", s[0][i]);
            assert!((t[0][i] - 100.0).abs() < 0.8, "{i}: {}", t[0][i]);
        }
    }
}
