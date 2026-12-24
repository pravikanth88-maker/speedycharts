//! The v1 indicator set. Each one is plain state plus an `update` step; history and
//! live bars run the same step (docs/ARCHITECTURE.md section 8).
//!
//! Conventions follow TA-Lib where it has the indicator: averages are seeded with the
//! simple mean of their first `p` inputs, Wilder smoothing uses `alpha = 1/p`, and the
//! first bar (which has no previous close) yields no true range or price change.

use crate::primitives::{Atr, Extremes, Sma, Smooth, Window, Wma, true_range};
use crate::{Bar, Indicator};
use speedycharts_model::time::Date;

macro_rules! boxed_clone {
    () => {
        fn boxed_clone(&self) -> Box<dyn Indicator> {
            Box::new(self.clone())
        }
    };
}

fn period(x: f64) -> usize {
    (x.round() as usize).max(1)
}

/// Simple, exponential or weighted moving average of the close (or of the volume).
#[derive(Clone, Debug)]
pub enum MovingAverage {
    Sma(Sma, usize),
    Ema(Smooth, usize),
    Wma(Wma, usize),
    VolumeSma(Sma, usize),
}

impl MovingAverage {
    pub fn sma(p: f64) -> Self {
        Self::Sma(Sma::new(period(p)), period(p))
    }
    pub fn ema(p: f64) -> Self {
        Self::Ema(Smooth::ema(period(p)), period(p))
    }
    pub fn wma(p: f64) -> Self {
        Self::Wma(Wma::new(period(p)), period(p))
    }
    pub fn volume(p: f64) -> Self {
        Self::VolumeSma(Sma::new(period(p)), period(p))
    }
}

impl Indicator for MovingAverage {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        match self {
            Self::Sma(_, p) | Self::Ema(_, p) | Self::Wma(_, p) | Self::VolumeSma(_, p) => p - 1,
        }
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        out[0] = match self {
            Self::Sma(s, _) => s.next(bar.close),
            Self::Ema(s, _) => s.next(bar.close),
            Self::Wma(s, _) => s.next(bar.close),
            Self::VolumeSma(s, _) => s.next(bar.volume),
        };
    }
    boxed_clone!();
}

/// Relative strength index (Wilder).
#[derive(Clone, Debug)]
pub struct Rsi {
    p: usize,
    prev: f64,
    gain: Smooth,
    loss: Smooth,
}

impl Rsi {
    pub fn new(p: f64) -> Self {
        let p = period(p);
        Self {
            p,
            prev: f64::NAN,
            gain: Smooth::wilder(p),
            loss: Smooth::wilder(p),
        }
    }
}

impl Indicator for Rsi {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        self.p
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let change = bar.close - self.prev;
        self.prev = bar.close;
        // The first bar has no change; NaN is skipped by the smoothing.
        let (up, down) = if change.is_nan() {
            (f64::NAN, f64::NAN)
        } else {
            (change.max(0.0), (-change).max(0.0))
        };
        let g = self.gain.next(up);
        let l = self.loss.next(down);
        out[0] = rsi(g, l);
    }
    boxed_clone!();
}

fn rsi(gain: f64, loss: f64) -> f64 {
    if gain.is_nan() || loss.is_nan() {
        f64::NAN
    } else if loss == 0.0 {
        if gain == 0.0 { 50.0 } else { 100.0 }
    } else {
        100.0 - 100.0 / (1.0 + gain / loss)
    }
}

/// MACD: histogram, MACD line, signal line.
#[derive(Clone, Debug)]
pub struct Macd {
    slow_p: usize,
    signal_p: usize,
    fast: Smooth,
    slow: Smooth,
    signal: Smooth,
}

impl Macd {
    pub fn new(fast: f64, slow: f64, signal: f64) -> Self {
        Self {
            slow_p: period(slow).max(period(fast)),
            signal_p: period(signal),
            fast: Smooth::ema(period(fast)),
            slow: Smooth::ema(period(slow)),
            signal: Smooth::ema(period(signal)),
        }
    }
}

impl Indicator for Macd {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        self.slow_p - 1 + self.signal_p - 1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let m = self.fast.next(bar.close) - self.slow.next(bar.close);
        let s = self.signal.next(m);
        out[0] = m - s;
        out[1] = if s.is_nan() { f64::NAN } else { m };
        out[2] = s;
    }
    boxed_clone!();
}

/// Average true range.
#[derive(Clone, Debug)]
pub struct AtrInd(Atr, usize);

impl AtrInd {
    pub fn new(p: f64) -> Self {
        Self(Atr::new(period(p)), period(p))
    }
}

impl Indicator for AtrInd {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        self.1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        out[0] = self.0.next(bar.high, bar.low, bar.close);
    }
    boxed_clone!();
}

/// Bollinger Bands: basis (SMA), upper, lower; population standard deviation.
#[derive(Clone, Debug)]
pub struct Bollinger {
    w: Window,
    mult: f64,
}

impl Bollinger {
    pub fn new(p: f64, mult: f64) -> Self {
        Self {
            w: Window::new(period(p)),
            mult,
        }
    }
}

impl Indicator for Bollinger {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        self.w.period() - 1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        if bar.close.is_nan() {
            out.fill(f64::NAN);
            return;
        }
        self.w.push(bar.close);
        let mean = self.w.mean();
        // Two passes over the window: exact, and cheap for usual periods.
        let n = self.w.period() as f64;
        let var = self.w.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n;
        let sd = var.sqrt();
        out[0] = mean;
        out[1] = mean + self.mult * sd;
        out[2] = mean - self.mult * sd;
    }
    boxed_clone!();
}

/// Donchian channel: upper (highest high), lower (lowest low), basis (their middle).
#[derive(Clone, Debug)]
pub struct Donchian(Extremes, usize);

impl Donchian {
    pub fn new(p: f64) -> Self {
        Self(Extremes::new(period(p)), period(p))
    }
}

impl Indicator for Donchian {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        self.1 - 1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let (hi, lo) = self.0.next(bar.high, bar.low);
        out[0] = hi;
        out[1] = lo;
        out[2] = (hi + lo) * 0.5;
    }
    boxed_clone!();
}

/// Keltner channel: basis (EMA of close), upper and lower at `mult` ATRs.
#[derive(Clone, Debug)]
pub struct Keltner {
    p: usize,
    atr_p: usize,
    ema: Smooth,
    atr: Atr,
    mult: f64,
}

impl Keltner {
    pub fn new(p: f64, mult: f64, atr_p: f64) -> Self {
        Self {
            p: period(p),
            atr_p: period(atr_p),
            ema: Smooth::ema(period(p)),
            atr: Atr::new(period(atr_p)),
            mult,
        }
    }
}

impl Indicator for Keltner {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        (self.p - 1).max(self.atr_p)
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let mid = self.ema.next(bar.close);
        let atr = self.atr.next(bar.high, bar.low, bar.close);
        // All three start together, once both the EMA and the ATR are ready.
        out[0] = if atr.is_nan() { f64::NAN } else { mid };
        out[1] = mid + self.mult * atr;
        out[2] = mid - self.mult * atr;
    }
    boxed_clone!();
}

/// Volume-weighted average price, restarting each session (calendar day in the given
/// UTC offset). Uses the typical price (high + low + close) / 3.
#[derive(Clone, Debug)]
pub struct Vwap {
    offset_secs: i64,
    day: i64,
    pv: f64,
    v: f64,
}

impl Vwap {
    pub fn new(offset_hours: f64) -> Self {
        Self {
            offset_secs: (offset_hours * 3600.0).round() as i64,
            day: i64::MIN,
            pv: 0.0,
            v: 0.0,
        }
    }
}

impl Indicator for Vwap {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        0
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let day = (bar.time + self.offset_secs).div_euclid(86_400);
        if day != self.day {
            self.day = day;
            self.pv = 0.0;
            self.v = 0.0;
        }
        let tp = (bar.high + bar.low + bar.close) / 3.0;
        if bar.volume.is_finite() && bar.volume > 0.0 {
            self.pv += tp * bar.volume;
            self.v += bar.volume;
        }
        out[0] = if self.v > 0.0 { self.pv / self.v } else { tp };
    }
    boxed_clone!();
}

/// Supertrend: the trailing stop while rising (output 0) or falling (output 1).
#[derive(Clone, Debug)]
pub struct Supertrend {
    atr_p: usize,
    atr: Atr,
    mult: f64,
    upper: f64,
    lower: f64,
    prev_close: f64,
    up: bool,
    started: bool,
}

impl Supertrend {
    pub fn new(atr_p: f64, mult: f64) -> Self {
        Self {
            atr_p: period(atr_p),
            atr: Atr::new(period(atr_p)),
            mult,
            upper: f64::NAN,
            lower: f64::NAN,
            prev_close: f64::NAN,
            up: true,
            started: false,
        }
    }
}

impl Indicator for Supertrend {
    fn outputs(&self) -> usize {
        2
    }
    fn warmup(&self) -> usize {
        self.atr_p
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let atr = self.atr.next(bar.high, bar.low, bar.close);
        let prev_close = self.prev_close;
        self.prev_close = bar.close;
        if atr.is_nan() {
            out.fill(f64::NAN);
            return;
        }
        let mid = (bar.high + bar.low) * 0.5;
        let (ub, lb) = (mid + self.mult * atr, mid - self.mult * atr);
        if !self.started {
            self.started = true;
            self.upper = ub;
            self.lower = lb;
            self.up = bar.close >= mid;
        } else {
            // Bands only move towards price, unless price closed through them.
            let upper = if ub < self.upper || prev_close > self.upper {
                ub
            } else {
                self.upper
            };
            let lower = if lb > self.lower || prev_close < self.lower {
                lb
            } else {
                self.lower
            };
            self.up = if self.up {
                bar.close >= lower
            } else {
                bar.close > upper
            };
            self.upper = upper;
            self.lower = lower;
        }
        out[0] = if self.up { self.lower } else { f64::NAN };
        out[1] = if self.up { f64::NAN } else { self.upper };
    }
    boxed_clone!();
}

/// Slow stochastic: %K (smoothed) and %D.
#[derive(Clone, Debug)]
pub struct Stochastic {
    p: (usize, usize, usize),
    ext: Extremes,
    k: Sma,
    d: Sma,
}

impl Stochastic {
    pub fn new(k: f64, smooth: f64, d: f64) -> Self {
        Self {
            p: (period(k), period(smooth), period(d)),
            ext: Extremes::new(period(k)),
            k: Sma::new(period(smooth)),
            d: Sma::new(period(d)),
        }
    }
}

impl Indicator for Stochastic {
    fn outputs(&self) -> usize {
        2
    }
    fn warmup(&self) -> usize {
        // %K comes first; %D follows `d - 1` bars later.
        self.p.0 - 1 + self.p.1 - 1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let (hh, ll) = self.ext.next(bar.high, bar.low);
        let raw = if hh.is_nan() {
            f64::NAN
        } else if hh > ll {
            100.0 * (bar.close - ll) / (hh - ll)
        } else {
            50.0
        };
        let k = self.k.next(raw);
        let d = self.d.next(k);
        out[0] = k;
        out[1] = d;
    }
    boxed_clone!();
}

/// Average directional index (Wilder): ADX, +DI, -DI.
#[derive(Clone, Debug)]
pub struct Adx {
    p: usize,
    prev: Option<(f64, f64, f64)>,
    tr: Smooth,
    plus: Smooth,
    minus: Smooth,
    adx: Smooth,
}

impl Adx {
    pub fn new(p: f64) -> Self {
        let p = period(p);
        Self {
            p,
            prev: None,
            tr: Smooth::wilder(p),
            plus: Smooth::wilder(p),
            minus: Smooth::wilder(p),
            adx: Smooth::wilder(p),
        }
    }
}

impl Indicator for Adx {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        // +DI and -DI come first; the ADX line follows `p - 1` bars later.
        self.p
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let Some((ph, pl, pc)) = self.prev.replace((bar.high, bar.low, bar.close)) else {
            out.fill(f64::NAN);
            return;
        };
        let up = bar.high - ph;
        let down = pl - bar.low;
        let plus_dm = if up > down && up > 0.0 { up } else { 0.0 };
        let minus_dm = if down > up && down > 0.0 { down } else { 0.0 };
        let tr = self.tr.next(true_range(bar.high, bar.low, pc));
        let p = self.plus.next(plus_dm);
        let m = self.minus.next(minus_dm);
        let (pdi, mdi) = if tr > 0.0 {
            (100.0 * p / tr, 100.0 * m / tr)
        } else if tr.is_nan() {
            (f64::NAN, f64::NAN)
        } else {
            (0.0, 0.0)
        };
        let dx = if pdi.is_nan() {
            f64::NAN
        } else if pdi + mdi > 0.0 {
            100.0 * (pdi - mdi).abs() / (pdi + mdi)
        } else {
            0.0
        };
        out[0] = self.adx.next(dx);
        out[1] = pdi;
        out[2] = mdi;
    }
    boxed_clone!();
}

/// On-balance volume, starting at zero.
#[derive(Clone, Debug, Default)]
pub struct Obv {
    prev: Option<f64>,
    total: f64,
}

impl Indicator for Obv {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        0
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        if let Some(prev) = self.prev {
            let v = if bar.volume.is_finite() {
                bar.volume
            } else {
                0.0
            };
            if bar.close > prev {
                self.total += v;
            } else if bar.close < prev {
                self.total -= v;
            }
        }
        self.prev = Some(bar.close);
        out[0] = self.total;
    }
    boxed_clone!();
}

/// The market's state as a strip: rising, falling or sideways. A trend needs a strong ADX;
/// its direction is the fast EMA against the slow one. Each output is 1 while it applies.
#[derive(Clone, Debug)]
pub struct Regime {
    fast: Smooth,
    slow: Smooth,
    adx: Adx,
    strong: f64,
    warmup: usize,
}

impl Regime {
    pub fn new(fast: f64, slow: f64, adx_p: f64, strong: f64) -> Self {
        let (f, s, a) = (period(fast), period(slow), period(adx_p));
        Self {
            fast: Smooth::ema(f),
            slow: Smooth::ema(s),
            adx: Adx::new(adx_p),
            strong,
            // The ADX is smoothed twice, after a first bar without a true range.
            warmup: (f - 1).max(s - 1).max(2 * a - 1),
        }
    }
}

impl Indicator for Regime {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        self.warmup
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let (f, s) = (self.fast.next(bar.close), self.slow.next(bar.close));
        let mut adx = [f64::NAN; 3];
        self.adx.update(bar, &mut adx);
        out.fill(f64::NAN);
        if f.is_nan() || s.is_nan() || adx[0].is_nan() {
            return;
        }
        let state = if adx[0] < self.strong || f == s {
            2
        } else {
            (f < s) as usize
        };
        out[state] = 1.0;
    }
    boxed_clone!();
}

/// An indicator computed from another one's output instead of the price: the average of an
/// RSI, for example. The output takes the place of open, high, low and close.
pub struct On {
    source: Box<dyn Indicator>,
    output: usize,
    values: Vec<f64>,
    ind: Box<dyn Indicator>,
}

impl On {
    /// `output` counts from 0; one the source doesn't have means its last.
    pub fn new(source: Box<dyn Indicator>, output: usize, ind: Box<dyn Indicator>) -> Self {
        let n = source.outputs();
        Self {
            output: output.min(n - 1),
            values: vec![f64::NAN; n],
            source,
            ind,
        }
    }
}

impl Indicator for On {
    fn outputs(&self) -> usize {
        self.ind.outputs()
    }
    /// The earliest it can be: the source's chosen output may start after its first one.
    fn warmup(&self) -> usize {
        self.source.warmup() + self.ind.warmup()
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        self.source.update(bar, &mut self.values);
        let v = self.values[self.output];
        if v.is_nan() {
            out.fill(f64::NAN);
            return;
        }
        let bar = Bar {
            open: v,
            high: v,
            low: v,
            close: v,
            ..*bar
        };
        self.ind.update(&bar, out);
    }
    fn boxed_clone(&self) -> Box<dyn Indicator> {
        Box::new(Self {
            source: self.source.boxed_clone(),
            output: self.output,
            values: self.values.clone(),
            ind: self.ind.boxed_clone(),
        })
    }
}

/// Parabolic SAR (Wilder): a stop that closes in on the price, below it (output 0) while
/// long and above it (output 1) while short.
#[derive(Clone, Debug)]
pub struct Sar {
    step: f64,
    max: f64,
    prev: Option<(f64, f64)>,
    started: bool,
    long: bool,
    sar: f64,
    /// The furthest price since the last turn.
    extreme: f64,
    speed: f64,
}

impl Sar {
    pub fn new(step: f64, max: f64) -> Self {
        Self {
            step: step.min(max),
            max,
            prev: None,
            started: false,
            long: true,
            sar: 0.0,
            extreme: 0.0,
            speed: step.min(max),
        }
    }
}

impl Indicator for Sar {
    fn outputs(&self) -> usize {
        2
    }
    fn warmup(&self) -> usize {
        1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        out.fill(f64::NAN);
        let (h, l) = (bar.high, bar.low);
        let Some((mut ph, mut pl)) = self.prev.replace((h, l)) else {
            return;
        };
        if !self.started {
            self.started = true;
            // It starts in the direction of the first move.
            self.long = !(pl - l > 0.0 && pl - l > h - ph);
            (self.sar, self.extreme) = if self.long { (pl, h) } else { (ph, l) };
            (ph, pl) = (h, l);
        }
        // Work as if long; mirrored when short.
        let s = if self.long { 1.0 } else { -1.0 };
        let (near, far) = if self.long { (l, h) } else { (h, l) };
        let near_before = if self.long { pl } else { ph };
        let far_before = if self.long { ph } else { pl };
        let shown;
        if near * s <= self.sar * s {
            // Touched: it turns, and starts from the furthest price.
            self.long = !self.long;
            shown = (self.extreme * s).max(far_before * s).max(far * s) * s;
            self.speed = self.step;
            self.extreme = near;
            let next = shown + self.speed * (self.extreme - shown);
            self.sar = (next * s).max(far_before * s).max(far * s) * s;
        } else {
            shown = self.sar;
            if far * s > self.extreme * s {
                self.extreme = far;
                self.speed = (self.speed + self.step).min(self.max);
            }
            let next = self.sar + self.speed * (self.extreme - self.sar);
            self.sar = (next * s).min(near_before * s).min(near * s) * s;
        }
        out[usize::from(!self.long)] = shown;
    }
    boxed_clone!();
}

/// A stretch of the calendar that something starts over with.
#[derive(Clone, Copy, Debug)]
struct Calendar {
    offset_secs: i64,
    /// 1 day, 2 week (from Monday), 3 month, 4 year.
    unit: u8,
}

impl Calendar {
    fn new(offset_hours: f64, unit: f64) -> Self {
        Self {
            offset_secs: (offset_hours * 3600.0).round() as i64,
            unit: unit as u8,
        }
    }
    /// Which day, week, month or year a time falls in.
    fn of(&self, time: i64) -> i64 {
        let day = (time + self.offset_secs).div_euclid(86_400);
        if self.unit <= 1 {
            return day;
        }
        if self.unit == 2 {
            return (day + 3).div_euclid(7);
        }
        let d = Date::from_unix(time, self.offset_secs);
        if self.unit == 3 {
            i64::from(d.year) * 12 + i64::from(d.month)
        } else {
            i64::from(d.year)
        }
    }
}

/// Pivot points from the previous day, week, month or year: the pivot, then resistance and
/// support 1 to 3.
#[derive(Clone, Debug)]
pub struct Pivots {
    calendar: Calendar,
    fibonacci: bool,
    now: Option<(i64, f64, f64, f64)>,
    levels: [f64; 7],
}

impl Pivots {
    pub fn new(offset_hours: f64, unit: f64, method: f64) -> Self {
        Self {
            calendar: Calendar::new(offset_hours, unit),
            fibonacci: method >= 2.0,
            now: None,
            levels: [f64::NAN; 7],
        }
    }
}

impl Indicator for Pivots {
    fn outputs(&self) -> usize {
        7
    }
    fn warmup(&self) -> usize {
        1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let key = self.calendar.of(bar.time);
        self.now = Some(match self.now {
            Some((k, h, l, _)) if k == key => (k, h.max(bar.high), l.min(bar.low), bar.close),
            before => {
                if let Some((_, h, l, c)) = before {
                    let (p, r) = ((h + l + c) / 3.0, h - l);
                    self.levels = if self.fibonacci {
                        let (a, b) = (0.382 * r, 0.618 * r);
                        [p, p + a, p - a, p + b, p - b, p + r, p - r]
                    } else {
                        let (r1, s1) = (2.0 * p - l, 2.0 * p - h);
                        [p, r1, s1, p + r, p - r, r1 + r, s1 - r]
                    };
                }
                (key, bar.high, bar.low, bar.close)
            }
        });
        out.copy_from_slice(&self.levels);
    }
    boxed_clone!();
}

/// VWAP of the day, week, month or year with bands at `mult` volume-weighted standard
/// deviations.
#[derive(Clone, Debug)]
pub struct VwapBands {
    calendar: Calendar,
    mult: f64,
    key: Option<i64>,
    volume: f64,
    mean: f64,
    /// Volume times squared distance from the mean.
    spread: f64,
}

impl VwapBands {
    pub fn new(offset_hours: f64, unit: f64, mult: f64) -> Self {
        Self {
            calendar: Calendar::new(offset_hours, unit),
            mult,
            key: None,
            volume: 0.0,
            mean: f64::NAN,
            spread: 0.0,
        }
    }
}

impl Indicator for VwapBands {
    fn outputs(&self) -> usize {
        3
    }
    fn warmup(&self) -> usize {
        0
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let key = self.calendar.of(bar.time);
        let tp = (bar.high + bar.low + bar.close) / 3.0;
        if self.key != Some(key) {
            self.key = Some(key);
            (self.volume, self.mean, self.spread) = (0.0, tp, 0.0);
        }
        if bar.volume.is_finite() && bar.volume > 0.0 {
            self.volume += bar.volume;
            let d = tp - self.mean;
            self.mean += d * bar.volume / self.volume;
            self.spread += bar.volume * d * (tp - self.mean);
        }
        let sd = if self.volume > 0.0 {
            (self.spread.max(0.0) / self.volume).sqrt()
        } else {
            0.0
        };
        out[0] = self.mean;
        out[1] = self.mean + self.mult * sd;
        out[2] = self.mean - self.mult * sd;
    }
    boxed_clone!();
}
