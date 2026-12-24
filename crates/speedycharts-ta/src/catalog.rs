//! The rest of the catalogue. Most entries are formulas ([`crate::formula`]), so what an
//! indicator does can be read right here; `$1`, `$2`, … are its settings.
//!
//! Ids are TA-Lib's names in lower case where TA-Lib has the indicator.

use crate::{BLUE, Def, GREY, ORANGE, OutputDef, PURPLE, ParamDef, Plot, RED, TEAL};
use crate::{line, mult, period};

const YELLOW: &str = "#fdd835";
const CYAN: &str = "#00bcd4";

const fn bars(name: &'static str, color: &'static str) -> OutputDef {
    OutputDef {
        name,
        plot: Plot::Histogram,
        color,
    }
}

const fn number(name: &'static str, default: f64, min: f64, max: f64) -> ParamDef {
    ParamDef {
        name,
        default,
        min,
        max,
        integer: false,
    }
}

const fn whole(name: &'static str, default: f64, min: f64, max: f64) -> ParamDef {
    ParamDef {
        name,
        default,
        min,
        max,
        integer: true,
    }
}

const OFFSET: ParamDef = number("UTC offset (h)", 5.5, -12.0, 14.0);
const YEAR: ParamDef = whole("Bars in a year", 252.0, 1.0, 1_000_000.0);

/// Over the price.
const fn over(
    group: &'static str,
    id: &'static str,
    name: &'static str,
    params: &'static [ParamDef],
    outputs: &'static [OutputDef],
    formula: &'static str,
) -> Def {
    Def {
        id,
        name,
        group,
        overlay: true,
        params,
        outputs,
        levels: &[],
        range: None,
        formula,
    }
}

/// In its own pane, with guide levels.
const fn pane(
    group: &'static str,
    id: &'static str,
    name: &'static str,
    params: &'static [ParamDef],
    outputs: &'static [OutputDef],
    levels: &'static [f64],
    formula: &'static str,
) -> Def {
    Def {
        id,
        name,
        group,
        overlay: false,
        params,
        outputs,
        levels,
        range: None,
        formula,
    }
}

/// The same with a fixed range from 0 to 100.
const fn percent(d: Def) -> Def {
    Def {
        range: Some((0.0, 100.0)),
        ..d
    }
}

const MA: &str = "Moving averages";
const TREND: &str = "Trend";
const BANDS: &str = "Bands and channels";
const MOM: &str = "Momentum";
const VOLUME: &str = "Volume";
const VOLA: &str = "Volatility";
const STATS: &str = "Statistics";
const CYCLE: &str = "Cycles";
const PRICE: &str = "Price";

#[rustfmt::skip]
pub(crate) static MORE: &[Def] = &[
    // ---- Moving averages ----
    over(MA, "dema", "Double EMA", &[period("Period", 20.0)], &[line("DEMA", TEAL)],
        "a = ema(close, $1); 2 * a - ema(a, $1)"),
    over(MA, "tema", "Triple EMA", &[period("Period", 20.0)], &[line("TEMA", CYAN)],
        "a = ema(close, $1); b = ema(a, $1); 3 * a - 3 * b + ema(b, $1)"),
    over(MA, "t3", "T3 (Tillson)", &[period("Period", 5.0), number("Volume factor", 0.7, 0.0, 1.0)], &[line("T3", PURPLE)],
        "e1 = ema(close, $1); e2 = ema(e1, $1); e3 = ema(e2, $1); e4 = ema(e3, $1); e5 = ema(e4, $1); e6 = ema(e5, $1); \
         (1 + 3*$2 + $2^3 + 3*$2^2) * e3 - (6*$2^2 + 3*$2 + 3*$2^3) * e4 + (3*$2^2 + 3*$2^3) * e5 - $2^3 * e6"),
    over(MA, "trima", "Triangular MA", &[period("Period", 20.0)], &[line("TRIMA", YELLOW)],
        "sma(sma(close, ceil($1 / 2)), floor($1 / 2) + 1)"),
    over(MA, "hma", "Hull MA", &[period("Period", 20.0)], &[line("HMA", ORANGE)],
        "wma(2 * wma(close, max(1, floor($1 / 2))) - wma(close, $1), floor(sqrt($1)))"),
    over(MA, "kama", "Kaufman Adaptive MA", &[period("Period", 10.0), period("Fast", 2.0), period("Slow", 30.0)], &[line("KAMA", BLUE)],
        "moved = abs(change(close, $1)); path = sum(abs(change(close)), $1); \
         er = if(path <= moved, 1, moved / path); k = (er * (2/($2+1) - 2/($3+1)) + 2/($3+1)) ^ 2; \
         recur(close[1] + k * (close - close[1]), prev + k * (close - prev))"),
    over(MA, "mama", "MESA Adaptive MA", &[number("Fast limit", 0.5, 0.01, 0.99), number("Slow limit", 0.05, 0.01, 0.99)],
        &[line("MAMA", BLUE), line("FAMA", ORANGE)], ""),
    over(MA, "smma", "Smoothed MA (Wilder)", &[period("Period", 14.0)], &[line("SMMA", PURPLE)], "rma(close, $1)"),
    over(MA, "vwma", "Volume-Weighted MA", &[period("Period", 20.0)], &[line("VWMA", TEAL)],
        "sum(close * volume, $1) / sum(volume, $1)"),
    over(MA, "alma", "Arnaud Legoux MA", &[period("Period", 9.0), number("Offset", 0.85, 0.0, 1.0), number("Sigma", 6.0, 0.1, 50.0)],
        &[line("ALMA", CYAN)], "alma(close, $1, $2, $3)"),
    over(MA, "zlema", "Zero-Lag EMA", &[period("Period", 20.0)], &[line("ZLEMA", YELLOW)],
        "lag = floor(($1 - 1) / 2); ema(2 * close - close[lag], $1)"),
    over(MA, "linearreg", "Linear Regression (LSMA)", &[period("Period", 14.0)], &[line("Linear regression", ORANGE)],
        "linreg(close, $1)"),
    over(MA, "tsf", "Time Series Forecast", &[period("Period", 14.0)], &[line("TSF", PURPLE)],
        "linreg(close, $1) + slope(close, $1)"),
    over(MA, "mcginley", "McGinley Dynamic", &[period("Period", 14.0)], &[line("McGinley", TEAL)],
        "recur(ema(close, $1), prev + (close - prev) / ($1 * (close / prev) ^ 4))"),
    over(MA, "vidya", "Variable Index Dynamic Average", &[period("Period", 14.0), period("Momentum period", 9.0)], &[line("VIDYA", BLUE)],
        "k = abs(chandemo($2)) / 100 * 2 / ($1 + 1); recur(close + 0 * k, prev + k * (close - prev))"),
    over(MA, "frama", "Fractal Adaptive MA", &[whole("Period", 16.0, 4.0, 2000.0)], &[line("FRAMA", ORANGE)],
        "half = floor($1 / 2); a = (highest(high, half) - lowest(low, half)) / half; \
         b = (highest(high, $1) - lowest(low, $1)) / $1; d = (ln(a + a[half]) - ln(b)) / ln(2); \
         k = max(0.01, min(1, exp(-4.6 * (d - 1)))); recur(close + 0 * k, prev + nz(k, 0.01) * (close - prev))"),
    over(MA, "median_ma", "Moving Median", &[period("Period", 9.0)], &[line("Median", CYAN)], "median(close, $1)"),
    over(MA, "ma_ribbon", "EMA Ribbon", &[period("First period", 10.0), period("Step", 10.0)],
        &[line("1", YELLOW), line("2", ORANGE), line("3", RED), line("4", PURPLE), line("5", BLUE), line("6", CYAN)],
        "ema(close, $1); ema(close, $1 + $2); ema(close, $1 + 2*$2); ema(close, $1 + 3*$2); ema(close, $1 + 4*$2); ema(close, $1 + 5*$2)"),
    over(MA, "gmma", "Guppy Multiple MA", &[],
        &[line("3", TEAL), line("5", TEAL), line("8", TEAL), line("10", TEAL), line("12", TEAL), line("15", TEAL),
          line("30", RED), line("35", RED), line("40", RED), line("45", RED), line("50", RED), line("60", RED)],
        "ema(close, 3); ema(close, 5); ema(close, 8); ema(close, 10); ema(close, 12); ema(close, 15); \
         ema(close, 30); ema(close, 35); ema(close, 40); ema(close, 45); ema(close, 50); ema(close, 60)"),

    // ---- Trend ----
    over(TREND, "sar", "Parabolic SAR", &[number("Step", 0.02, 0.001, 1.0), number("Maximum", 0.2, 0.001, 1.0)],
        &[line("Up", TEAL), line("Down", RED)], ""),
    over(TREND, "ichimoku", "Ichimoku Cloud",
        &[period("Conversion", 9.0), period("Base", 26.0), period("Span B", 52.0), whole("Displacement", 26.0, 1.0, 500.0)],
        &[line("Conversion", BLUE), line("Base", RED), line("Span A", TEAL), line("Span B", ORANGE)],
        "conv = (highest(high, $1) + lowest(low, $1)) / 2; base = (highest(high, $2) + lowest(low, $2)) / 2; \
         conv; base; ((conv + base) / 2)[$4 - 1]; ((highest(high, $3) + lowest(low, $3)) / 2)[$4 - 1]"),
    over(TREND, "alligator", "Williams Alligator",
        &[period("Jaw", 13.0), period("Teeth", 8.0), period("Lips", 5.0)],
        &[line("Jaw", BLUE), line("Teeth", RED), line("Lips", TEAL)],
        "rma(hl2, $1)[8]; rma(hl2, $2)[5]; rma(hl2, $3)[3]"),
    pane(TREND, "gator", "Gator Oscillator", &[period("Jaw", 13.0), period("Teeth", 8.0), period("Lips", 5.0)],
        &[bars("Upper", TEAL), bars("Lower", RED)], &[0.0],
        "jaw = rma(hl2, $1)[8]; teeth = rma(hl2, $2)[5]; lips = rma(hl2, $3)[3]; abs(jaw - teeth); -abs(teeth - lips)"),
    over(TREND, "fractals", "Fractal Levels (Williams)", &[whole("Bars each side", 2.0, 1.0, 50.0)],
        &[line("Last high", RED), line("Last low", TEAL)],
        "w = 2 * $1 + 1; hh = highest(high, w); ll = lowest(low, w); \
         recur(if(high[$1] == hh, hh, na), if(high[$1] == hh, hh, prev)); \
         recur(if(low[$1] == ll, ll, na), if(low[$1] == ll, ll, prev))"),
    over(TREND, "chandelier", "Chandelier Exit", &[period("Period", 22.0), mult("ATR multiple", 3.0)],
        &[line("Long", TEAL), line("Short", RED)],
        "highest(high, $1) - $2 * atr($1); lowest(low, $1) + $2 * atr($1)"),
    over(TREND, "chande_kroll", "Chande Kroll Stop", &[period("ATR period", 10.0), mult("ATR multiple", 1.0), period("Stop period", 9.0)],
        &[line("Long", TEAL), line("Short", RED)],
        "lowest(lowest(low, $1) + $2 * atr($1), $3); highest(highest(high, $1) - $2 * atr($1), $3)"),
    over(TREND, "pivots", "Pivot Points",
        &[OFFSET, whole("Previous: 1 day, 2 week, 3 month, 4 year", 1.0, 1.0, 4.0), whole("1 classic, 2 Fibonacci", 1.0, 1.0, 2.0)],
        &[line("P", ORANGE), line("R1", RED), line("S1", TEAL), line("R2", RED), line("S2", TEAL), line("R3", RED), line("S3", TEAL)], ""),
    percent(pane(TREND, "aroon", "Aroon", &[period("Period", 14.0)], &[line("Up", ORANGE), line("Down", BLUE)], &[30.0, 70.0],
        "100 * ($1 - sincehigh(high, $1 + 1)) / $1; 100 * ($1 - sincelow(low, $1 + 1)) / $1")),
    pane(TREND, "aroonosc", "Aroon Oscillator", &[period("Period", 14.0)], &[line("Aroon oscillator", BLUE)], &[0.0],
        "100 * (sincelow(low, $1 + 1) - sincehigh(high, $1 + 1)) / $1"),
    pane(TREND, "dx", "Directional Movement Index", &[period("Period", 14.0)], &[line("DX", RED)], &[],
        "p = adx($1).plusdi; m = adx($1).minusdi; if(p + m == 0, 0, 100 * abs(p - m) / (p + m))"),
    pane(TREND, "adxr", "ADX Rating", &[period("Period", 14.0)], &[line("ADXR", RED)], &[25.0],
        "x = adx($1); (x + x[$1 - 1]) / 2"),
    pane(TREND, "plus_dm", "Plus Directional Movement", &[period("Period", 14.0)], &[line("+DM", TEAL)], &[],
        "up = change(high); down = -change(low); $1 * rma(if(up > down and up > 0, up, 0 * up), $1)"),
    pane(TREND, "minus_dm", "Minus Directional Movement", &[period("Period", 14.0)], &[line("-DM", RED)], &[],
        "up = change(high); down = -change(low); $1 * rma(if(down > up and down > 0, down, 0 * up), $1)"),
    pane(TREND, "vortex", "Vortex Indicator", &[period("Period", 14.0)], &[line("VI+", TEAL), line("VI-", RED)], &[1.0],
        "t = sum(tr, $1); sum(abs(high - low[1]), $1) / t; sum(abs(low - high[1]), $1) / t"),
    pane(TREND, "mass", "Mass Index", &[period("Period", 25.0), period("EMA period", 9.0)], &[line("Mass", BLUE)], &[26.5, 27.0],
        "a = ema(high - low, $2); sum(a / ema(a, $2), $1)"),
    percent(pane(TREND, "chop", "Choppiness Index", &[whole("Period", 14.0, 2.0, 2000.0)], &[line("Choppiness", BLUE)], &[38.2, 61.8],
        "100 * log10(sum(tr, $1) / (highest(high, $1) - lowest(low, $1))) / log10($1)")),
    pane(TREND, "efficiency", "Efficiency Ratio (Kaufman)", &[period("Period", 10.0)], &[line("Efficiency", PURPLE)], &[],
        "abs(change(close, $1)) / sum(abs(change(close)), $1)"),
    pane(TREND, "dpo", "Detrended Price Oscillator", &[period("Period", 21.0)], &[line("DPO", TEAL)], &[0.0],
        "close[floor($1 / 2) + 1] - sma(close, $1)"),

    // ---- Bands and channels ----
    over(BANDS, "envelope", "Envelope", &[period("Period", 20.0), number("Percent", 2.5, 0.01, 100.0)],
        &[line("Basis", ORANGE), line("Upper", BLUE), line("Lower", BLUE)],
        "m = sma(close, $1); m; m * (1 + $2 / 100); m * (1 - $2 / 100)"),
    over(BANDS, "accbands", "Acceleration Bands", &[period("Period", 20.0)],
        &[line("Upper", BLUE), line("Middle", ORANGE), line("Lower", BLUE)],
        "w = if(high + low == 0, 0, 4 * (high - low) / (high + low)); sma(high * (1 + w), $1); sma(close, $1); sma(low * (1 - w), $1)"),
    over(BANDS, "starc", "STARC Bands", &[period("Period", 6.0), period("ATR period", 15.0), mult("ATR multiple", 2.0)],
        &[line("Basis", ORANGE), line("Upper", TEAL), line("Lower", TEAL)],
        "m = sma(close, $1); m; m + $3 * atr($2); m - $3 * atr($2)"),
    over(BANDS, "atr_bands", "ATR Bands", &[period("ATR period", 14.0), mult("ATR multiple", 2.0)],
        &[line("Upper", TEAL), line("Lower", RED)], "close + $2 * atr($1); close - $2 * atr($1)"),
    over(BANDS, "linreg_channel", "Linear Regression Bands", &[whole("Period", 100.0, 3.0, 2000.0), mult("Deviations", 2.0)],
        &[line("Basis", ORANGE), line("Upper", BLUE), line("Lower", BLUE)],
        "m = linreg(close, $1); e = stdev(close, $1) * sqrt(max(0, 1 - nz(rsquared(close, $1)))); m; m + $2 * e; m - $2 * e"),
    over(BANDS, "vwap_bands", "VWAP Bands",
        &[OFFSET, whole("Per: 1 day, 2 week, 3 month, 4 year", 1.0, 1.0, 4.0), mult("Deviations", 2.0)],
        &[line("VWAP", PURPLE), line("Upper", TEAL), line("Lower", TEAL)], ""),
    over(BANDS, "midpoint", "Midpoint of Closes", &[period("Period", 14.0)], &[line("Midpoint", ORANGE)],
        "(highest(close, $1) + lowest(close, $1)) / 2"),
    over(BANDS, "midprice", "Midpoint of High and Low", &[period("Period", 14.0)], &[line("Midprice", ORANGE)],
        "(highest(high, $1) + lowest(low, $1)) / 2"),
    pane(BANDS, "percent_b", "Bollinger %B", &[period("Period", 20.0), mult("Std dev", 2.0)], &[line("%B", TEAL)], &[0.0, 0.5, 1.0],
        "s = $2 * stdev(close, $1); m = sma(close, $1); (close - m + s) / (2 * s)"),
    pane(BANDS, "bbw", "Bollinger Band Width", &[period("Period", 20.0), mult("Std dev", 2.0)], &[line("Width %", BLUE)], &[],
        "200 * $2 * stdev(close, $1) / sma(close, $1)"),

    // ---- Momentum ----
    pane(MOM, "mom", "Momentum", &[period("Period", 10.0)], &[line("Momentum", BLUE)], &[0.0], "change(close, $1)"),
    pane(MOM, "roc", "Rate of Change %", &[period("Period", 10.0)], &[line("ROC", BLUE)], &[0.0], "roc(close, $1)"),
    pane(MOM, "rocp", "Rate of Change (fraction)", &[period("Period", 10.0)], &[line("ROCP", BLUE)], &[0.0], "change(close, $1) / close[$1]"),
    pane(MOM, "rocr", "Rate of Change (ratio)", &[period("Period", 10.0)], &[line("ROCR", BLUE)], &[1.0], "close / close[$1]"),
    pane(MOM, "rocr100", "Rate of Change (ratio × 100)", &[period("Period", 10.0)], &[line("ROCR100", BLUE)], &[100.0], "100 * close / close[$1]"),
    pane(MOM, "cci", "Commodity Channel Index", &[period("Period", 20.0)], &[line("CCI", BLUE)], &[-100.0, 100.0],
        "d = dev(hlc3, $1); if(d == 0, 0, (hlc3 - sma(hlc3, $1)) / (0.015 * d))"),
    pane(MOM, "cmo", "Chande Momentum Oscillator", &[period("Period", 14.0)], &[line("CMO", BLUE)], &[-50.0, 0.0, 50.0],
        "2 * rsi(close, $1) - 100"),
    pane(MOM, "chandemo", "Chande Momentum (sums)", &[period("Period", 9.0)], &[line("Chande MO", BLUE)], &[-50.0, 0.0, 50.0],
        "t = sum(abs(change(close)), $1); if(t == 0, 0, 100 * change(close, $1) / t)"),
    Def { range: Some((-100.0, 0.0)), ..pane(MOM, "willr", "Williams %R", &[period("Period", 14.0)], &[line("%R", PURPLE)], &[-80.0, -20.0],
        "hh = highest(high, $1); ll = lowest(low, $1); if(hh == ll, 0, -100 * (hh - close) / (hh - ll))") },
    pane(MOM, "bop", "Balance of Power", &[period("Smoothing", 1.0)], &[line("BOP", RED)], &[0.0],
        "sma(if(high <= low, 0, (close - open) / (high - low)), $1)"),
    pane(MOM, "apo", "Absolute Price Oscillator", &[period("Fast", 12.0), period("Slow", 26.0)], &[line("APO", BLUE)], &[0.0],
        "ema(close, $1) - ema(close, $2)"),
    pane(MOM, "ppo", "Percentage Price Oscillator", &[period("Fast", 12.0), period("Slow", 26.0), period("Signal", 9.0)],
        &[bars("Histogram", TEAL), line("PPO", BLUE), line("Signal", ORANGE)], &[0.0],
        "s = ema(close, $2); p = 100 * (ema(close, $1) - s) / s; g = ema(p, $3); p - g; p; g"),
    percent(pane(MOM, "mfi", "Money Flow Index", &[period("Period", 14.0)], &[line("MFI", PURPLE)], &[20.0, 80.0],
        "f = hlc3 * volume; d = change(hlc3); up = sum(if(d > 0, f, 0), $1); down = sum(if(d < 0, f, 0), $1); \
         if(up + down == 0, 0, 100 * up / (up + down))")),
    percent(pane(MOM, "stochf", "Fast Stochastic", &[period("%K", 5.0), period("%D", 3.0)], &[line("%K", BLUE), line("%D", ORANGE)], &[20.0, 80.0],
        "hh = highest(high, $1); ll = lowest(low, $1); k = if(hh > ll, 100 * (close - ll) / (hh - ll), 50); k; sma(k, $2)")),
    percent(pane(MOM, "stochrsi", "Stochastic RSI",
        &[period("RSI period", 14.0), period("Stochastic period", 14.0), period("%K smoothing", 3.0), period("%D", 3.0)],
        &[line("%K", BLUE), line("%D", ORANGE)], &[20.0, 80.0],
        "r = rsi(close, $1); hh = highest(r, $2); ll = lowest(r, $2); k = sma(if(hh > ll, 100 * (r - ll) / (hh - ll), 50), $3); k; sma(k, $4)")),
    pane(MOM, "smi", "Stochastic Momentum Index", &[period("Period", 10.0), period("Smoothing", 3.0), period("Signal", 10.0)],
        &[line("SMI", BLUE), line("Signal", ORANGE)], &[-40.0, 0.0, 40.0],
        "hh = highest(high, $1); ll = lowest(low, $1); s = 200 * ema(ema(close - (hh + ll) / 2, $2), $2) / ema(ema(hh - ll, $2), $2); s; ema(s, $3)"),
    pane(MOM, "trix", "TRIX", &[period("Period", 18.0), period("Signal", 9.0)], &[line("TRIX", RED), line("Signal", ORANGE)], &[0.0],
        "t = roc(ema(ema(ema(close, $1), $1), $1), 1); t; ema(t, $2)"),
    pane(MOM, "tsi", "True Strength Index", &[period("Long", 25.0), period("Short", 13.0), period("Signal", 13.0)],
        &[line("TSI", BLUE), line("Signal", RED)], &[0.0],
        "d = change(close); t = 100 * ema(ema(d, $1), $2) / ema(ema(abs(d), $1), $2); t; ema(t, $3)"),
    percent(pane(MOM, "ultosc", "Ultimate Oscillator", &[period("Fast", 7.0), period("Middle", 14.0), period("Slow", 28.0)],
        &[line("UO", RED)], &[30.0, 70.0],
        "b = close - min(low, close[1]); \
         100 * (4 * sum(b, $1) / sum(tr, $1) + 2 * sum(b, $2) / sum(tr, $2) + sum(b, $3) / sum(tr, $3)) / 7")),
    percent(pane(MOM, "imi", "Intraday Momentum Index", &[period("Period", 14.0)], &[line("IMI", PURPLE)], &[30.0, 70.0],
        "d = close - open; 100 * sum(max(d, 0), $1) / sum(abs(d), $1)")),
    pane(MOM, "ao", "Awesome Oscillator", &[period("Fast", 5.0), period("Slow", 34.0)], &[bars("AO", TEAL)], &[0.0],
        "sma(hl2, $1) - sma(hl2, $2)"),
    pane(MOM, "ac", "Accelerator Oscillator", &[], &[bars("AC", TEAL)], &[0.0],
        "a = sma(hl2, 5) - sma(hl2, 34); a - sma(a, 5)"),
    pane(MOM, "bull_bear", "Bull and Bear Power (Elder Ray)", &[period("Period", 13.0)], &[bars("Bull", TEAL), bars("Bear", RED)], &[0.0],
        "m = ema(close, $1); high - m; low - m"),
    pane(MOM, "rvgi", "Relative Vigor Index", &[period("Period", 10.0)], &[line("RVGI", TEAL), line("Signal", RED)], &[0.0],
        "a = close - open; b = high - low; \
         r = sma((a + 2*a[1] + 2*a[2] + a[3]) / 6, $1) / sma((b + 2*b[1] + 2*b[2] + b[3]) / 6, $1); r; (r + 2*r[1] + 2*r[2] + r[3]) / 6"),
    pane(MOM, "kst", "Know Sure Thing", &[], &[line("KST", TEAL), line("Signal", RED)], &[0.0],
        "k = sma(roc(close, 10), 10) + 2 * sma(roc(close, 15), 10) + 3 * sma(roc(close, 20), 10) + 4 * sma(roc(close, 30), 15); k; sma(k, 9)"),
    pane(MOM, "coppock", "Coppock Curve", &[period("WMA period", 10.0), period("Long", 14.0), period("Short", 11.0)], &[line("Coppock", BLUE)], &[0.0],
        "wma(roc(close, $2) + roc(close, $3), $1)"),
    percent(pane(MOM, "connors_rsi", "Connors RSI", &[period("RSI period", 3.0), period("Streak period", 2.0), period("Rank period", 100.0)],
        &[line("CRSI", BLUE)], &[30.0, 70.0],
        "s = recur(0 * close, if(close > close[1], max(prev, 0) + 1, if(close < close[1], min(prev, 0) - 1, 0))); \
         (rsi(close, $1) + rsi(s, $2) + percentrank(roc(close, 1), $3)) / 3")),
    pane(MOM, "fisher", "Fisher Transform", &[period("Period", 9.0)], &[line("Fisher", BLUE), line("Trigger", ORANGE)], &[-1.5, 0.0, 1.5],
        "hh = highest(hl2, $1); ll = lowest(hl2, $1); r = if(hh > ll, (hl2 - ll) / (hh - ll) - 0.5, 0); \
         x = recur(0.66 * r, max(-0.999, min(0.999, 0.66 * r + 0.67 * prev))); \
         f = recur(0.5 * ln((1 + x) / (1 - x)), 0.5 * ln((1 + x) / (1 - x)) + 0.5 * prev); f; f[1]"),
    pane(MOM, "wavetrend", "WaveTrend", &[period("Channel", 10.0), period("Average", 21.0)], &[line("WT1", TEAL), line("WT2", RED)], &[-60.0, 0.0, 60.0],
        "e = ema(hlc3, $1); d = ema(abs(hlc3 - e), $1); t = ema((hlc3 - e) / (0.015 * d), $2); t; sma(t, 4)"),
    percent(pane(MOM, "stc", "Schaff Trend Cycle", &[period("Fast", 23.0), period("Slow", 50.0), period("Cycle", 10.0)],
        &[line("STC", PURPLE)], &[25.0, 75.0],
        "m = ema(close, $1) - ema(close, $2); a = highest(m, $3); b = lowest(m, $3); \
         k = if(a > b, 100 * (m - b) / (a - b), 50); d = recur(k, prev + 0.5 * (k - prev)); \
         a2 = highest(d, $3); b2 = lowest(d, $3); k2 = if(a2 > b2, 100 * (d - b2) / (a2 - b2), 50); recur(k2, prev + 0.5 * (k2 - prev))")),
    pane(MOM, "squeeze", "Squeeze Momentum",
        &[period("Period", 20.0), mult("Std dev", 2.0), mult("ATR multiple", 1.5)],
        &[bars("Momentum", TEAL), line("Squeezed", ORANGE)], &[0.0],
        "mid = ((highest(high, $1) + lowest(low, $1)) / 2 + sma(close, $1)) / 2; \
         linreg(close - mid, $1); if($2 * stdev(close, $1) < $3 * sma(tr, $1), 0, na)"),
    pane(MOM, "disparity", "Disparity Index", &[period("Period", 14.0)], &[line("Disparity %", BLUE)], &[0.0],
        "100 * (close / ema(close, $1) - 1)"),
    percent(pane(MOM, "psy", "Psychological Line", &[period("Period", 12.0)], &[line("Up bars %", BLUE)], &[25.0, 75.0],
        "100 * sma(close > close[1], $1)")),
    pane(MOM, "qstick", "Qstick", &[period("Period", 14.0)], &[line("Qstick", TEAL)], &[0.0], "sma(close - open, $1)"),

    // ---- Volume ----
    pane(VOLUME, "ad", "Accumulation/Distribution", &[], &[line("AD", BLUE)], &[],
        "cum(if(high > low, (2 * close - low - high) / (high - low), 0) * volume)"),
    pane(VOLUME, "adosc", "Chaikin Oscillator", &[period("Fast", 3.0), period("Slow", 10.0)], &[line("ADOSC", RED)], &[0.0],
        "ema(ad, $1) - ema(ad, $2)"),
    pane(VOLUME, "cmf", "Chaikin Money Flow", &[period("Period", 20.0)], &[line("CMF", TEAL)], &[0.0],
        "sum(if(high > low, (2 * close - low - high) / (high - low), 0) * volume, $1) / sum(volume, $1)"),
    pane(VOLUME, "force", "Force Index (Elder)", &[period("Period", 13.0)], &[line("Force", RED)], &[0.0],
        "ema(change(close) * volume, $1)"),
    pane(VOLUME, "eom", "Ease of Movement", &[period("Period", 14.0), number("Divisor", 10000.0, 1.0, 1e12)], &[line("EOM", TEAL)], &[0.0],
        "sma($2 * change(hl2) * (high - low) / volume, $1)"),
    pane(VOLUME, "klinger", "Klinger Oscillator", &[period("Fast", 34.0), period("Slow", 55.0), period("Signal", 13.0)],
        &[line("Klinger", BLUE), line("Signal", ORANGE)], &[0.0],
        "f = if(change(hlc3) >= 0, volume, -volume); k = ema(f, $1) - ema(f, $2); k; ema(k, $3)"),
    pane(VOLUME, "nvi", "Negative Volume Index", &[period("Average", 255.0)], &[line("NVI", BLUE), line("Average", ORANGE)], &[],
        "n = recur(1000 + 0 * close, if(volume < volume[1], prev * close / close[1], prev)); n; ema(n, $1)"),
    pane(VOLUME, "pvi", "Positive Volume Index", &[period("Average", 255.0)], &[line("PVI", BLUE), line("Average", ORANGE)], &[],
        "n = recur(1000 + 0 * close, if(volume > volume[1], prev * close / close[1], prev)); n; ema(n, $1)"),
    pane(VOLUME, "pvt", "Price Volume Trend", &[], &[line("PVT", BLUE)], &[], "cum(change(close) / close[1] * volume)"),
    pane(VOLUME, "volume_osc", "Volume Oscillator %", &[period("Fast", 5.0), period("Slow", 10.0)], &[line("Volume osc", BLUE)], &[0.0],
        "100 * (ema(volume, $1) / ema(volume, $2) - 1)"),
    pane(VOLUME, "vroc", "Volume Rate of Change %", &[period("Period", 14.0)], &[line("VROC", BLUE)], &[0.0], "roc(volume, $1)"),
    pane(VOLUME, "rvol", "Relative Volume", &[period("Period", 20.0)], &[bars("RVOL", TEAL)], &[1.0], "volume / sma(volume, $1)"),
    pane(VOLUME, "turnover", "Turnover (price × volume)", &[period("Average", 20.0)], &[bars("Turnover", GREY), line("Average", ORANGE)], &[],
        "hlc3 * volume; sma(hlc3 * volume, $1)"),

    // ---- Volatility ----
    pane(VOLA, "natr", "Normalised ATR %", &[period("Period", 14.0)], &[line("NATR", RED)], &[], "100 * atr($1) / close"),
    pane(VOLA, "trange", "True Range", &[], &[line("TR", RED)], &[], "tr"),
    pane(VOLA, "adr", "Average Daily Range", &[period("Period", 14.0)], &[line("ADR", ORANGE)], &[], "sma(high - low, $1)"),
    pane(VOLA, "stddev", "Standard Deviation", &[period("Period", 20.0)], &[line("Std dev", BLUE)], &[], "stdev(close, $1)"),
    pane(VOLA, "hv", "Historical Volatility %", &[whole("Period", 20.0, 2.0, 2000.0), YEAR], &[line("HV", BLUE)], &[],
        "100 * stdev(ln(close / close[1]), $1) * sqrt($2 * $1 / ($1 - 1))"),
    pane(VOLA, "parkinson", "Parkinson Volatility %", &[period("Period", 20.0), YEAR], &[line("Parkinson", TEAL)], &[],
        "100 * sqrt($2 * sma(ln(high / low) ^ 2, $1) / (4 * ln(2)))"),
    pane(VOLA, "garman_klass", "Garman-Klass Volatility %", &[period("Period", 20.0), YEAR], &[line("Garman-Klass", PURPLE)], &[],
        "100 * sqrt($2 * sma(0.5 * ln(high / low) ^ 2 - (2 * ln(2) - 1) * ln(close / open) ^ 2, $1))"),
    percent(pane(VOLA, "rvi", "Relative Volatility Index", &[period("Std dev period", 10.0), period("Period", 14.0)], &[line("RVI", PURPLE)], &[20.0, 80.0],
        "s = stdev(close, $1); d = change(close); up = ema(if(d > 0, s, 0 * s), $2); down = ema(if(d <= 0, s, 0 * s), $2); 100 * up / (up + down)")),
    pane(VOLA, "ulcer", "Ulcer Index", &[period("Period", 14.0)], &[line("Ulcer", RED)], &[],
        "sqrt(sma((100 * (close / highest(close, $1) - 1)) ^ 2, $1))"),
    pane(VOLA, "chaikin_vol", "Chaikin Volatility %", &[period("Period", 10.0), period("Change over", 10.0)], &[line("Chaikin vol", RED)], &[0.0],
        "roc(ema(high - low, $1), $2)"),

    // ---- Statistics ----
    pane(STATS, "zscore", "Z-Score", &[period("Period", 20.0)], &[line("Z", BLUE)], &[-2.0, 0.0, 2.0],
        "(close - sma(close, $1)) / stdev(close, $1)"),
    pane(STATS, "var", "Variance", &[period("Period", 20.0)], &[line("Variance", BLUE)], &[], "stdev(close, $1) ^ 2"),
    pane(STATS, "avgdev", "Average Deviation", &[period("Period", 14.0)], &[line("Average deviation", BLUE)], &[], "dev(close, $1)"),
    pane(STATS, "linearreg_slope", "Linear Regression Slope", &[period("Period", 14.0)], &[line("Slope", BLUE)], &[0.0], "slope(close, $1)"),
    pane(STATS, "linearreg_angle", "Linear Regression Angle", &[period("Period", 14.0)], &[line("Angle", BLUE)], &[0.0],
        "atan(slope(close, $1)) * 180 / pi"),
    over(STATS, "linearreg_intercept", "Linear Regression Intercept", &[period("Period", 14.0)], &[line("Intercept", BLUE)],
        "linreg(close, $1) - slope(close, $1) * ($1 - 1)"),
    pane(STATS, "r_squared", "R-Squared", &[period("Period", 14.0)], &[line("R²", PURPLE)], &[], "rsquared(close, $1)"),
    percent(pane(STATS, "percent_rank", "Percent Rank", &[period("Period", 100.0)], &[line("Rank", BLUE)], &[20.0, 80.0],
        "percentrank(close, $1)")),
    pane(STATS, "log_return", "Log Return %", &[period("Bars", 1.0)], &[bars("Return", GREY)], &[0.0], "100 * ln(close / close[$1])"),
    pane(STATS, "drawdown", "Drawdown %", &[], &[line("Drawdown", RED)], &[0.0],
        "top = recur(high, max(prev, high)); 100 * (close / top - 1)"),
    pane(STATS, "sharpe", "Rolling Sharpe Ratio", &[whole("Period", 63.0, 2.0, 2000.0), YEAR], &[line("Sharpe", TEAL)], &[0.0],
        "r = close / close[1] - 1; sma(r, $1) / (stdev(r, $1) * sqrt($1 / ($1 - 1))) * sqrt($2)"),
    pane(STATS, "autocorrelation", "Autocorrelation of Returns", &[whole("Period", 50.0, 3.0, 2000.0), period("Lag", 1.0)], &[line("Autocorrelation", PURPLE)], &[0.0],
        "r = ln(close / close[1]); correlation(r, r[$2], $1)"),

    // ---- Cycles ----
    over(CYCLE, "ht_trendline", "Hilbert Trendline", &[], &[line("Trendline", ORANGE)], ""),
    pane(CYCLE, "ht_dcperiod", "Dominant Cycle Period", &[], &[line("Period", BLUE)], &[], ""),
    pane(CYCLE, "ht_dcphase", "Dominant Cycle Phase", &[], &[line("Phase", BLUE)], &[], ""),
    pane(CYCLE, "ht_phasor", "Hilbert Phasor", &[], &[line("In phase", BLUE), line("Quadrature", ORANGE)], &[0.0], ""),
    pane(CYCLE, "ht_sine", "Hilbert Sine Wave", &[], &[line("Sine", BLUE), line("Lead sine", ORANGE)], &[0.0], ""),
    pane(CYCLE, "ht_trendmode", "Trend or Cycle (Hilbert)", &[], &[bars("Trend", TEAL)], &[], ""),

    // ---- Price ----
    over(PRICE, "avgprice", "Average Price (OHLC/4)", &[], &[line("Average price", BLUE)], "ohlc4"),
    over(PRICE, "medprice", "Median Price (HL/2)", &[], &[line("Median price", ORANGE)], "hl2"),
    over(PRICE, "typprice", "Typical Price (HLC/3)", &[], &[line("Typical price", PURPLE)], "hlc3"),
    over(PRICE, "wclprice", "Weighted Close", &[], &[line("Weighted close", TEAL)], "(high + low + 2 * close) / 4"),
];
