//! Technical indicators: one implementation for history and live bars, parity-tested.
//! No GPU or I/O dependencies (docs/ARCHITECTURE.md section 8).
//!
//! - [`batch`] runs an indicator over a whole series.
//! - [`Live`] runs it bar by bar: [`Live::push`] when a bar opens, [`Live::revise_last`]
//!   on every tick of the forming bar. Only the forming bar's values change; once a bar
//!   is closed its values are final (no repainting).

mod catalog;
mod cycles;
pub mod formula;
pub mod indicators;
pub mod patterns;
pub mod primitives;

use indicators::*;
use speedycharts_model::Bars;
use std::sync::LazyLock;

/// One OHLCV bar. `time` is seconds since the Unix epoch (UTC) of the bar's start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Bar {
    pub fn of(bars: &Bars, i: usize) -> Self {
        Self {
            time: bars.time[i],
            open: bars.open[i],
            high: bars.high[i],
            low: bars.low[i],
            close: bars.close[i],
            volume: bars.volume[i],
        }
    }
}

/// An indicator's state. `update` takes the next bar and writes one value per output
/// (NaN while warming up).
pub trait Indicator: Send {
    fn outputs(&self) -> usize;
    /// Index of the first bar where any output is valid.
    fn warmup(&self) -> usize;
    fn update(&mut self, bar: &Bar, out: &mut [f64]);
    fn boxed_clone(&self) -> Box<dyn Indicator>;
}

/// Outputs as columns, one value per bar.
pub type Columns = Vec<Vec<f64>>;

/// Run an indicator over every bar.
pub fn batch(mut ind: Box<dyn Indicator>, bars: &Bars) -> Columns {
    let n = bars.len();
    let k = ind.outputs();
    let mut cols = vec![Vec::with_capacity(n); k];
    let mut out = vec![f64::NAN; k];
    for i in 0..n {
        ind.update(&Bar::of(bars, i), &mut out);
        for (c, &v) in cols.iter_mut().zip(&out) {
            c.push(v);
        }
    }
    cols
}

/// An indicator fed bar by bar, with a forming last bar.
pub struct Live {
    /// State after the last closed bar.
    closed: Box<dyn Indicator>,
    /// State including the forming bar.
    current: Box<dyn Indicator>,
    columns: Columns,
    out: Vec<f64>,
}

impl Live {
    pub fn new(ind: Box<dyn Indicator>) -> Self {
        let k = ind.outputs();
        Self {
            closed: ind.boxed_clone(),
            current: ind,
            columns: vec![Vec::new(); k],
            out: vec![f64::NAN; k],
        }
    }

    /// Start from history: every bar but the last is closed; the last one may still
    /// be forming (revise it with [`Live::revise_last`]). As fast as [`batch`], and
    /// gives the same values.
    pub fn with_history(mut ind: Box<dyn Indicator>, bars: &Bars) -> Self {
        let n = bars.len();
        let k = ind.outputs();
        let mut columns: Columns = vec![Vec::with_capacity(n + 1024); k];
        let mut out = vec![f64::NAN; k];
        for i in 0..n.saturating_sub(1) {
            ind.update(&Bar::of(bars, i), &mut out);
            for (c, &v) in columns.iter_mut().zip(&out) {
                c.push(v);
            }
        }
        let mut live = Self {
            closed: ind.boxed_clone(),
            current: ind,
            columns,
            out,
        };
        if n > 0 {
            live.current.update(&Bar::of(bars, n - 1), &mut live.out);
            for (c, &v) in live.columns.iter_mut().zip(&live.out) {
                c.push(v);
            }
        }
        live
    }

    /// Bars seen.
    pub fn len(&self) -> usize {
        self.columns.first().map_or(0, Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A new bar opened: the previous one is now closed and final.
    pub fn push(&mut self, bar: &Bar) {
        if !self.columns[0].is_empty() {
            self.closed = self.current.boxed_clone();
        }
        self.current = self.closed.boxed_clone();
        self.current.update(bar, &mut self.out);
        for (c, &v) in self.columns.iter_mut().zip(&self.out) {
            c.push(v);
        }
    }

    /// The forming bar changed (a new tick). Recomputes only its values.
    pub fn revise_last(&mut self, bar: &Bar) {
        if self.columns[0].is_empty() {
            return self.push(bar);
        }
        self.current = self.closed.boxed_clone();
        self.current.update(bar, &mut self.out);
        for (c, &v) in self.columns.iter_mut().zip(&self.out) {
            *c.last_mut().expect("not empty") = v;
        }
    }

    pub fn columns(&self) -> &Columns {
        &self.columns
    }
}

/// A parameter as the UI shows it.
#[derive(Clone, Copy, Debug)]
pub struct ParamDef {
    pub name: &'static str,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// Whole numbers only (periods).
    pub integer: bool,
}

/// How an output is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plot {
    Line,
    Histogram,
}

#[derive(Clone, Copy, Debug)]
pub struct OutputDef {
    pub name: &'static str,
    pub plot: Plot,
    /// Default colour, `#rrggbb`.
    pub color: &'static str,
}

/// What the UI needs to know about an indicator.
#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub id: &'static str,
    pub name: &'static str,
    /// The heading it is listed under.
    pub group: &'static str,
    /// Drawn over the price by default (else in its own pane).
    pub overlay: bool,
    pub params: &'static [ParamDef],
    pub outputs: &'static [OutputDef],
    /// Horizontal guide levels (e.g. 30 and 70 for RSI).
    pub levels: &'static [f64],
    /// A fixed value range for the pane (e.g. 0–100), else fitted to the data.
    pub range: Option<(f64, f64)>,
    /// What it computes, when that is written as a formula ([`formula`]); `$1` is the first
    /// parameter. Empty when it is written in Rust.
    pub formula: &'static str,
}

impl Def {
    /// Every parameter: given or default, within its limits.
    pub fn settings(&self, params: &[f64]) -> Vec<f64> {
        self.params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let v = params.get(i).copied().filter(|v| v.is_finite());
                let v = v.unwrap_or(p.default);
                let v = if p.integer { v.round() } else { v };
                v.clamp(p.min, p.max)
            })
            .collect()
    }
}

const fn period(name: &'static str, default: f64) -> ParamDef {
    ParamDef {
        name,
        default,
        min: 1.0,
        max: 2000.0,
        integer: true,
    }
}

const fn mult(name: &'static str, default: f64) -> ParamDef {
    ParamDef {
        name,
        default,
        min: 0.1,
        max: 20.0,
        integer: false,
    }
}

const fn line(name: &'static str, color: &'static str) -> OutputDef {
    OutputDef {
        name,
        plot: Plot::Line,
        color,
    }
}

const BLUE: &str = "#2962ff";
const ORANGE: &str = "#ff9800";
const PURPLE: &str = "#ab47bc";
const TEAL: &str = "#26a69a";
const RED: &str = "#ef5350";
const GREY: &str = "#787b86";

/// The first ones, written in Rust; the rest are in [`mod@catalog`].
static FIRST: &[Def] = &[
    Def {
        id: "sma",
        name: "SMA",
        group: "Moving averages",
        formula: "",
        overlay: true,
        params: &[period("Period", 20.0)],
        outputs: &[line("SMA", BLUE)],
        levels: &[],
        range: None,
    },
    Def {
        id: "ema",
        name: "EMA",
        group: "Moving averages",
        formula: "",
        overlay: true,
        params: &[period("Period", 20.0)],
        outputs: &[line("EMA", ORANGE)],
        levels: &[],
        range: None,
    },
    Def {
        id: "wma",
        name: "WMA",
        group: "Moving averages",
        formula: "",
        overlay: true,
        params: &[period("Period", 20.0)],
        outputs: &[line("WMA", PURPLE)],
        levels: &[],
        range: None,
    },
    Def {
        id: "bollinger",
        name: "Bollinger Bands",
        group: "Bands and channels",
        formula: "",
        overlay: true,
        params: &[period("Period", 20.0), mult("Std dev", 2.0)],
        outputs: &[
            line("Basis", ORANGE),
            line("Upper", BLUE),
            line("Lower", BLUE),
        ],
        levels: &[],
        range: None,
    },
    Def {
        id: "donchian",
        name: "Donchian Channel",
        group: "Bands and channels",
        formula: "",
        overlay: true,
        params: &[period("Period", 20.0)],
        outputs: &[
            line("Upper", BLUE),
            line("Lower", BLUE),
            line("Basis", ORANGE),
        ],
        levels: &[],
        range: None,
    },
    Def {
        id: "keltner",
        name: "Keltner Channel",
        group: "Bands and channels",
        formula: "",
        overlay: true,
        params: &[
            period("Period", 20.0),
            mult("ATR multiple", 2.0),
            period("ATR period", 10.0),
        ],
        outputs: &[
            line("Basis", ORANGE),
            line("Upper", TEAL),
            line("Lower", TEAL),
        ],
        levels: &[],
        range: None,
    },
    Def {
        id: "vwap",
        name: "VWAP (session)",
        group: "Volume",
        formula: "",
        overlay: true,
        params: &[ParamDef {
            name: "Session UTC offset (h)",
            default: 5.5,
            min: -12.0,
            max: 14.0,
            integer: false,
        }],
        outputs: &[line("VWAP", PURPLE)],
        levels: &[],
        range: None,
    },
    Def {
        id: "supertrend",
        name: "Supertrend",
        group: "Trend",
        formula: "",
        overlay: true,
        params: &[period("ATR period", 10.0), mult("Multiplier", 3.0)],
        outputs: &[line("Up", TEAL), line("Down", RED)],
        levels: &[],
        range: None,
    },
    Def {
        id: "rsi",
        name: "RSI",
        group: "Momentum",
        formula: "",
        overlay: false,
        params: &[period("Period", 14.0)],
        outputs: &[line("RSI", PURPLE)],
        levels: &[30.0, 70.0],
        range: Some((0.0, 100.0)),
    },
    Def {
        id: "macd",
        name: "MACD",
        group: "Momentum",
        formula: "",
        overlay: false,
        params: &[
            period("Fast", 12.0),
            period("Slow", 26.0),
            period("Signal", 9.0),
        ],
        outputs: &[
            OutputDef {
                name: "Histogram",
                plot: Plot::Histogram,
                color: TEAL,
            },
            line("MACD", BLUE),
            line("Signal", ORANGE),
        ],
        levels: &[0.0],
        range: None,
    },
    Def {
        id: "stochastic",
        name: "Stochastic",
        group: "Momentum",
        formula: "",
        overlay: false,
        params: &[
            period("%K", 14.0),
            period("%K smoothing", 3.0),
            period("%D", 3.0),
        ],
        outputs: &[line("%K", BLUE), line("%D", ORANGE)],
        levels: &[20.0, 80.0],
        range: Some((0.0, 100.0)),
    },
    Def {
        id: "atr",
        name: "ATR",
        group: "Volatility",
        formula: "",
        overlay: false,
        params: &[period("Period", 14.0)],
        outputs: &[line("ATR", RED)],
        levels: &[],
        range: None,
    },
    Def {
        id: "adx",
        name: "ADX / DMI",
        group: "Trend",
        formula: "",
        overlay: false,
        params: &[period("Period", 14.0)],
        outputs: &[line("ADX", RED), line("+DI", TEAL), line("-DI", ORANGE)],
        levels: &[25.0],
        range: None,
    },
    Def {
        id: "regime",
        name: "Regime",
        group: "Trend",
        formula: "",
        overlay: false,
        params: &[
            period("Fast EMA", 20.0),
            period("Slow EMA", 50.0),
            period("ADX period", 14.0),
            ParamDef {
                name: "Trend from ADX",
                default: 20.0,
                min: 0.0,
                max: 100.0,
                integer: false,
            },
        ],
        outputs: &[
            OutputDef {
                name: "Bullish",
                plot: Plot::Histogram,
                color: TEAL,
            },
            OutputDef {
                name: "Bearish",
                plot: Plot::Histogram,
                color: RED,
            },
            OutputDef {
                name: "Sideways",
                plot: Plot::Histogram,
                color: GREY,
            },
        ],
        levels: &[],
        range: Some((0.0, 1.0)),
    },
    Def {
        id: "obv",
        name: "On-Balance Volume",
        group: "Volume",
        formula: "",
        overlay: false,
        params: &[],
        outputs: &[line("OBV", BLUE)],
        levels: &[],
        range: None,
    },
    Def {
        id: "volume_ma",
        name: "Volume MA",
        group: "Volume",
        formula: "",
        overlay: false,
        params: &[period("Period", 20.0)],
        outputs: &[line("Volume MA", GREY)],
        levels: &[],
        range: None,
    },
];

static CATALOG: LazyLock<Vec<Def>> =
    LazyLock::new(|| FIRST.iter().chain(catalog::MORE).copied().collect());

/// Every built-in indicator.
pub fn catalog() -> &'static [Def] {
    &CATALOG
}

pub fn def(id: &str) -> Option<&'static Def> {
    catalog().iter().find(|d| d.id == id)
}

/// Build an indicator. Missing parameters take their defaults; values are clamped to
/// the parameter's range.
pub fn create(id: &str, params: &[f64]) -> Result<Box<dyn Indicator>, String> {
    let d = def(id).ok_or_else(|| format!("unknown indicator '{id}'"))?;
    let p = d.settings(params);
    if !d.formula.is_empty() {
        let program = formula::compile(d.formula, &p, &|_| None).map_err(|e| e.to_string())?;
        return Ok(Box::new(program.formula));
    }
    Ok(match id {
        "sma" => Box::new(MovingAverage::sma(p[0])),
        "ema" => Box::new(MovingAverage::ema(p[0])),
        "wma" => Box::new(MovingAverage::wma(p[0])),
        "volume_ma" => Box::new(MovingAverage::volume(p[0])),
        "bollinger" => Box::new(Bollinger::new(p[0], p[1])),
        "donchian" => Box::new(Donchian::new(p[0])),
        "keltner" => Box::new(Keltner::new(p[0], p[1], p[2])),
        "vwap" => Box::new(Vwap::new(p[0])),
        "supertrend" => Box::new(Supertrend::new(p[0], p[1])),
        "rsi" => Box::new(Rsi::new(p[0])),
        "macd" => Box::new(Macd::new(p[0], p[1], p[2])),
        "stochastic" => Box::new(Stochastic::new(p[0], p[1], p[2])),
        "atr" => Box::new(AtrInd::new(p[0])),
        "adx" => Box::new(Adx::new(p[0])),
        "regime" => Box::new(Regime::new(p[0], p[1], p[2], p[3])),
        "obv" => Box::new(Obv::default()),
        "sar" => Box::new(Sar::new(p[0], p[1])),
        "pivots" => Box::new(Pivots::new(p[0], p[1], p[2])),
        "vwap_bands" => Box::new(VwapBands::new(p[0], p[1], p[2])),
        "mama" => Box::new(cycles::Mama::new(p[0], p[1])),
        _ if id.starts_with("ht_") => {
            Box::new(cycles::Hilbert::new(id).expect("listed in the catalogue"))
        }
        _ => unreachable!("catalog and create disagree on '{id}'"),
    })
}

#[cfg(test)]
mod parity;
