//! Formulas: `ema(close, 9) - ema(close, 21)`, `rsi(14)`, `RELIANCE / TCS`.
//!
//! A formula is compiled into a flat list of steps that run once per bar, each with its own
//! state, so it costs the same for history and for live bars and never repaints. Most of
//! the catalogue ([`crate::catalog`]) is written as formulas too.
//!
//! - Fields: `open high low close volume` (`o h l c v`), `hl2 hlc3 ohlc4 tr`.
//! - `x[3]`: the value three bars ago. `+ - * / % ^`, comparisons, `and or not`.
//! - Several lines: statements split by `;`. `name = …` is a value to use further on; every
//!   other statement is drawn.
//! - Other symbols by name (`TCS`, `NSE:TCS`, `"NIFTY 50"`), with `.high` and so on. Their
//!   bars are matched by time; the price before stands in for a missing bar.
//! - `recur(start, next)`: `next` may use `prev`, its own value one bar ago.
//!
//! Anything that can't be worked out (a division by zero, too few bars) is NaN: a gap.

use crate::primitives::{Extremes, Sma, Smooth, Window, Wma, true_range};
use crate::{Bar, Indicator};
use speedycharts_model::Bars;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// Limits that keep a typed formula from freezing the chart.
const MAX_NODES: usize = 2000;
const MAX_DEPTH: usize = 60;
pub const MAX_OUTPUTS: usize = 12;
const MAX_PERIOD: f64 = 5000.0;

/// What is wrong, and where in the text (a character position).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub at: usize,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (at character {})", self.message, self.at + 1)
    }
}

type Res<T> = Result<T, Error>;

fn fail<T>(at: usize, message: impl Into<String>) -> Res<T> {
    Err(Error {
        at,
        message: message.into(),
    })
}

/// Another symbol's bars. They may be replaced while formulas that read them run.
#[derive(Debug, Default)]
pub struct Other(RwLock<OtherBars>);

#[derive(Debug, Default)]
struct OtherBars {
    bars: Bars,
    /// A bar that starts this much later still counts as the same one: daily bars of two
    /// sources may be stamped at different hours of the day.
    slack: i64,
    /// How long after a bar its price still stands in for one that is missing.
    keeps: i64,
}

impl Other {
    pub fn new(bars: Bars) -> Self {
        let o = Self::default();
        o.set(bars);
        o
    }

    pub fn set(&self, bars: Bars) {
        const DAY: i64 = 86_400;
        let mut steps: Vec<i64> = bars.time.windows(2).map(|w| w[1] - w[0]).collect();
        steps.sort_unstable();
        let step = steps.get(steps.len() / 2).copied().unwrap_or(0);
        *self.0.write().expect("no panic while writing") = OtherBars {
            bars,
            slack: if step >= DAY * 9 / 10 {
                step / 2 - 1
            } else {
                0
            },
            // Over a long weekend.
            keeps: (5 * step).max(4 * DAY),
        };
    }

    /// Replace every bar from `tail`'s first time on.
    pub fn update(&self, tail: &Bars) {
        let had = self.0.read().expect("no panic while writing").bars.len();
        if had < 3 {
            // Too few to tell their step from.
            let mut bars = self.0.read().expect("no panic while writing").bars.clone();
            bars.splice_tail(tail);
            self.set(bars);
        } else {
            let mut o = self.0.write().expect("no panic while writing");
            o.bars.splice_tail(tail);
        }
    }

    /// How much later than another symbol's bar one of these may start and still be the same.
    pub fn slack(&self) -> i64 {
        self.0.read().expect("no panic while writing").slack
    }

    pub fn is_empty(&self) -> bool {
        self.0
            .read()
            .expect("no panic while writing")
            .bars
            .is_empty()
    }

    pub fn times(&self) -> Vec<i64> {
        self.0
            .read()
            .expect("no panic while writing")
            .bars
            .time
            .clone()
    }

    /// The value at `time`. A missing bar has the price of the one before it, and no volume.
    fn at(&self, time: i64, f: Field) -> f64 {
        let o = self.0.read().expect("no panic while writing");
        let b = &o.bars;
        let Some(i) = b
            .time
            .partition_point(|&x| x <= time + o.slack)
            .checked_sub(1)
        else {
            return f64::NAN;
        };
        let age = time - b.time[i];
        if age > o.keeps {
            return f64::NAN;
        }
        match f {
            Field::Open => b.open[i],
            Field::High => b.high[i],
            Field::Low => b.low[i],
            Field::Close => b.close[i],
            Field::Volume if age > o.slack => 0.0,
            Field::Volume => b.volume[i],
        }
    }
}

// ---- Reading the text ----

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Text(String),
    Param(usize),
    Op(&'static str),
    End,
}

fn tokens(text: &str) -> Res<Vec<(usize, Tok)>> {
    const OPS: [&str; 25] = [
        "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "^", "<", ">", "=", "(", ")",
        "[", "]", ",", ";", ".", "!", "×", "÷",
    ];
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let at = i;
        let ch = c[i];
        if ch == '\n' {
            out.push((at, Tok::Op(";")));
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit()
            || (ch == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            // "20MICRONS" and "3MINDIA" are symbols, not numbers.
            if c.get(i).is_some_and(|x| x.is_ascii_alphabetic()) {
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | ':')) {
                    i += 1;
                }
                out.push((at, Tok::Name(c[at..i].iter().collect())));
                continue;
            }
            let s: String = c[at..i].iter().collect();
            match s.parse() {
                Ok(v) => out.push((at, Tok::Num(v))),
                Err(_) => return fail(at, format!("'{s}' is not a number")),
            }
        } else if ch == '$' {
            i += 1;
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
            let n: String = c[at + 1..i].iter().collect();
            match n.parse::<usize>() {
                Ok(n) if n > 0 => out.push((at, Tok::Param(n - 1))),
                _ => return fail(at, "'$' needs a parameter number"),
            }
        } else if ch.is_alphabetic() || ch == '_' {
            while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | ':')) {
                i += 1;
            }
            out.push((at, Tok::Name(c[at..i].iter().collect())));
        } else if ch == '"' || ch == '\'' {
            i += 1;
            while i < c.len() && c[i] != ch {
                i += 1;
            }
            if i == c.len() {
                return fail(at, "the quote is not closed");
            }
            out.push((at, Tok::Text(c[at + 1..i].iter().collect())));
            i += 1;
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let one = ch.to_string();
            match OPS.iter().find(|o| **o == two || **o == one) {
                Some(&o) => {
                    i += o.chars().count();
                    out.push((
                        at,
                        Tok::Op(match o {
                            "×" => "*",
                            "÷" => "/",
                            o => o,
                        }),
                    ));
                }
                None => return fail(at, format!("'{ch}' is not understood here")),
            }
        }
    }
    out.push((c.len(), Tok::End));
    Ok(out)
}

#[derive(Clone, Debug)]
struct Ast {
    at: usize,
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Num(f64),
    Param(usize),
    Name(String),
    Symbol(String),
    Call(String, Vec<Ast>),
    Member(Box<Ast>, String),
    Back(Box<Ast>, Box<Ast>),
    Neg(Box<Ast>),
    Not(Box<Ast>),
    Bin(Bin, Box<Ast>, Box<Ast>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
    Min,
    Max,
    Atan2,
}

struct Parser {
    toks: Vec<(usize, Tok)>,
    i: usize,
    depth: usize,
}

struct Statement {
    at: usize,
    name: Option<String>,
    value: Ast,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].1
    }
    fn at(&self) -> usize {
        self.toks[self.i].0
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.i].1.clone();
        self.i = (self.i + 1).min(self.toks.len() - 1);
        t
    }
    fn eat(&mut self, op: &str) -> bool {
        let hit = matches!(self.peek(), Tok::Op(o) if *o == op);
        if hit {
            self.i += 1;
        }
        hit
    }
    fn need(&mut self, op: &str) -> Res<()> {
        if self.eat(op) {
            Ok(())
        } else {
            fail(self.at(), format!("'{op}' is missing"))
        }
    }

    fn statements(&mut self) -> Res<Vec<Statement>> {
        let mut out = Vec::new();
        loop {
            while self.eat(";") {}
            if *self.peek() == Tok::End {
                break;
            }
            let at = self.at();
            let name = match (
                self.peek(),
                &self.toks[(self.i + 1).min(self.toks.len() - 1)].1,
            ) {
                (Tok::Name(n), Tok::Op("=")) => Some(n.clone()),
                _ => None,
            };
            if name.is_some() {
                self.i += 2;
            }
            let value = self.expr(0)?;
            out.push(Statement { at, name, value });
            if *self.peek() != Tok::End && !self.eat(";") {
                return fail(self.at(), "an operator or ';' is missing");
            }
        }
        if out.is_empty() {
            return fail(0, "the formula is empty");
        }
        Ok(out)
    }

    fn binary(&self) -> Option<(Bin, u8)> {
        Some(match self.peek() {
            Tok::Op(o) => match *o {
                "||" => (Bin::Or, 1),
                "&&" => (Bin::And, 2),
                "==" => (Bin::Eq, 3),
                "!=" => (Bin::Ne, 3),
                "<" => (Bin::Lt, 4),
                "<=" => (Bin::Le, 4),
                ">" => (Bin::Gt, 4),
                ">=" => (Bin::Ge, 4),
                "+" => (Bin::Add, 5),
                "-" => (Bin::Sub, 5),
                "*" => (Bin::Mul, 6),
                "/" => (Bin::Div, 6),
                "%" => (Bin::Rem, 6),
                "^" => (Bin::Pow, 8),
                _ => return None,
            },
            Tok::Name(n) if n.eq_ignore_ascii_case("or") => (Bin::Or, 1),
            Tok::Name(n) if n.eq_ignore_ascii_case("and") => (Bin::And, 2),
            _ => return None,
        })
    }

    fn expr(&mut self, min: u8) -> Res<Ast> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return fail(self.at(), "the formula is nested too deeply");
        }
        let mut left = self.unary()?;
        while let Some((op, p)) = self.binary() {
            if p < min {
                break;
            }
            let at = self.at();
            self.i += 1;
            // Powers group from the right: 2 ^ 3 ^ 2 is 2 ^ 9.
            let right = self.expr(if op == Bin::Pow { p } else { p + 1 })?;
            left = Ast {
                at,
                kind: Kind::Bin(op, Box::new(left), Box::new(right)),
            };
        }
        self.depth -= 1;
        Ok(left)
    }

    fn unary(&mut self) -> Res<Ast> {
        let at = self.at();
        if self.eat("-") {
            // -2 ^ 2 is -4.
            let x = self.expr(7)?;
            return Ok(Ast {
                at,
                kind: Kind::Neg(Box::new(x)),
            });
        }
        if self.eat("+") {
            return self.expr(7);
        }
        let not = matches!(self.peek(), Tok::Name(n) if n.eq_ignore_ascii_case("not"));
        if not || matches!(self.peek(), Tok::Op("!")) {
            self.i += 1;
            let x = self.expr(3)?;
            return Ok(Ast {
                at,
                kind: Kind::Not(Box::new(x)),
            });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Res<Ast> {
        let mut x = self.primary()?;
        loop {
            let at = self.at();
            if self.eat("[") {
                let n = self.expr(0)?;
                self.need("]")?;
                x = Ast {
                    at,
                    kind: Kind::Back(Box::new(x), Box::new(n)),
                };
            } else if self.eat(".") {
                match self.next() {
                    Tok::Name(n) => {
                        x = Ast {
                            at,
                            kind: Kind::Member(Box::new(x), n),
                        }
                    }
                    _ => return fail(at, "a name is missing after '.'"),
                }
            } else {
                return Ok(x);
            }
        }
    }

    fn primary(&mut self) -> Res<Ast> {
        let at = self.at();
        let kind = match self.next() {
            Tok::Num(v) => Kind::Num(v),
            Tok::Param(i) => Kind::Param(i),
            Tok::Text(s) if !s.trim().is_empty() => Kind::Symbol(s.trim().to_string()),
            Tok::Text(_) => return fail(at, "the quotes are empty"),
            Tok::Name(n) => {
                if self.eat("(") {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.expr(0)?);
                            if self.eat(")") {
                                break;
                            }
                            if !self.eat(",") {
                                return fail(self.at(), "')' is missing");
                            }
                        }
                    }
                    Kind::Call(n, args)
                } else {
                    Kind::Name(n)
                }
            }
            Tok::Op("(") => {
                let x = self.expr(0)?;
                self.need(")")?;
                return Ok(x);
            }
            Tok::End => return fail(at, "something is missing at the end"),
            Tok::Op(o) => return fail(at, format!("'{o}' is not expected here")),
        };
        Ok(Ast { at, kind })
    }
}

// ---- Steps ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Open,
    High,
    Low,
    Close,
    Volume,
}

impl Field {
    fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "open" => Self::Open,
            "high" => Self::High,
            "low" => Self::Low,
            "close" => Self::Close,
            "volume" => Self::Volume,
            _ => return None,
        })
    }
    fn of(self, b: &Bar) -> f64 {
        match self {
            Self::Open => b.open,
            Self::High => b.high,
            Self::Low => b.low,
            Self::Close => b.close,
            Self::Volume => b.volume,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Un {
    Not,
    Abs,
    Sqrt,
    Ln,
    Log10,
    Exp,
    Sign,
    Floor,
    Ceil,
    Round,
    Sin,
    Cos,
    Tan,
    Atan,
    Asin,
    Acos,
    Sinh,
    Cosh,
    Tanh,
}

impl Un {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "abs" => Self::Abs,
            "sqrt" => Self::Sqrt,
            "ln" | "log" => Self::Ln,
            "log10" => Self::Log10,
            "exp" => Self::Exp,
            "sign" => Self::Sign,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "round" => Self::Round,
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "atan" => Self::Atan,
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "sinh" => Self::Sinh,
            "cosh" => Self::Cosh,
            "tanh" => Self::Tanh,
            _ => return None,
        })
    }
    fn of(self, x: f64) -> f64 {
        match self {
            Self::Not => truth(x == 0.0, x, 0.0),
            Self::Abs => x.abs(),
            Self::Sqrt => x.sqrt(),
            Self::Ln => x.ln(),
            Self::Log10 => x.log10(),
            Self::Exp => x.exp(),
            Self::Sign => {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    x
                }
            }
            Self::Floor => x.floor(),
            Self::Ceil => x.ceil(),
            Self::Round => x.round(),
            Self::Sin => x.sin(),
            Self::Cos => x.cos(),
            Self::Tan => x.tan(),
            Self::Atan => x.atan(),
            Self::Asin => x.asin(),
            Self::Acos => x.acos(),
            Self::Sinh => x.sinh(),
            Self::Cosh => x.cosh(),
            Self::Tanh => x.tanh(),
        }
    }
}

/// 1 or 0, or NaN when either side is unknown.
fn truth(v: bool, a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        f64::from(u8::from(v))
    }
}

impl Bin {
    fn of(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Add => a + b,
            Self::Sub => a - b,
            Self::Mul => a * b,
            Self::Div => a / b,
            Self::Rem => a % b,
            Self::Pow => a.powf(b),
            Self::Lt => truth(a < b, a, b),
            Self::Le => truth(a <= b, a, b),
            Self::Gt => truth(a > b, a, b),
            Self::Ge => truth(a >= b, a, b),
            Self::Eq => truth(a == b, a, b),
            Self::Ne => truth(a != b, a, b),
            Self::And => truth(a != 0.0 && b != 0.0, a, b),
            Self::Or => truth(a != 0.0 || b != 0.0, a, b),
            Self::Min => truth(true, a, b) * a.min(b),
            Self::Max => truth(true, a, b) * a.max(b),
            Self::Atan2 => a.atan2(b),
        }
    }
}

/// Something worked out from the last `n` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    Sum,
    StDev,
    MeanDev,
    Median,
    LinReg,
    Slope,
    RSquared,
    /// Bars since the highest or lowest value (the newest of equals).
    SinceHigh,
    SinceLow,
    /// Share of the earlier values that are not above the newest, in percent.
    Rank,
}

impl Over {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "sum" => Self::Sum,
            "stdev" => Self::StDev,
            "dev" => Self::MeanDev,
            "median" => Self::Median,
            "linreg" => Self::LinReg,
            "slope" => Self::Slope,
            "rsquared" => Self::RSquared,
            "sincehigh" => Self::SinceHigh,
            "sincelow" => Self::SinceLow,
            "percentrank" => Self::Rank,
            _ => return None,
        })
    }

    fn of(self, w: &Window) -> f64 {
        if !w.full() {
            return f64::NAN;
        }
        let n = w.period() as f64;
        let mean = w.mean();
        match self {
            Self::Sum => w.sum(),
            Self::StDev => (w.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n).sqrt(),
            Self::MeanDev => w.iter().map(|x| (x - mean).abs()).sum::<f64>() / n,
            Self::Median => {
                let mut v: Vec<f64> = w.iter().collect();
                v.sort_unstable_by(f64::total_cmp);
                let m = v.len() / 2;
                if v.len() % 2 == 1 {
                    v[m]
                } else {
                    (v[m - 1] + v[m]) * 0.5
                }
            }
            Self::LinReg | Self::Slope | Self::RSquared => {
                // x runs from -(n-1)/2 to (n-1)/2, so its sum is zero.
                let mid = (n - 1.0) * 0.5;
                let (mut sxy, mut syy) = (0.0, 0.0);
                for (i, y) in w.iter().enumerate() {
                    sxy += (i as f64 - mid) * (y - mean);
                    syy += (y - mean) * (y - mean);
                }
                let sxx = n * (n * n - 1.0) / 12.0;
                let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
                match self {
                    Self::Slope => slope,
                    Self::RSquared => sxy * sxy / (sxx * syy),
                    _ => mean + slope * mid,
                }
            }
            Self::SinceHigh | Self::SinceLow => {
                let mut best = (f64::NAN, 0);
                for (i, x) in w.iter().enumerate() {
                    let better = match self {
                        Self::SinceHigh => x >= best.0,
                        _ => x <= best.0,
                    };
                    if better || best.0.is_nan() {
                        best = (x, i);
                    }
                }
                n - 1.0 - best.1 as f64
            }
            Self::Rank => {
                let last = w.iter().last().unwrap_or(f64::NAN);
                let below = w.iter().filter(|&x| x <= last).count() - 1;
                100.0 * below as f64 / (n - 1.0).max(1.0)
            }
        }
    }
}

struct Inner(Box<dyn Indicator>);

impl Clone for Inner {
    fn clone(&self) -> Self {
        Self(self.0.boxed_clone())
    }
}

#[derive(Clone)]
enum Step {
    Const(f64),
    Field(Field),
    /// High less low, or the reach from the last close if that is longer.
    TrueRange(f64),
    Other(Arc<Other>, Field),
    Un(Un, usize),
    Bin(Bin, usize, usize),
    If(usize, usize, usize),
    /// The second value where the first is unknown.
    Nz(usize, usize),
    Back(usize, Vec<f64>, usize),
    Sma(usize, Sma),
    Smooth(usize, Smooth),
    Wma(usize, Wma),
    High(usize, Extremes),
    Low(usize, Extremes),
    Over(Over, usize, Window),
    /// Weights from oldest to newest.
    Weighted(usize, Window, Arc<[f64]>),
    Corr(usize, usize, Window, Window),
    Beta(usize, usize, Window, Window),
    Cum(usize, f64),
    Since(usize, f64),
    Prev(usize),
    Recur {
        slot: usize,
        start: usize,
        next: usize,
    },
    /// Another indicator, with what it is fed (else the bar) and all of its outputs.
    Run(Inner, Option<usize>, Vec<f64>),
    Output(usize, usize),
}

/// A compiled formula, ready to run bar by bar.
#[derive(Clone)]
pub struct Formula {
    steps: Vec<Step>,
    values: Vec<f64>,
    slots: Vec<f64>,
    outputs: Vec<usize>,
    warmup: usize,
}

impl Indicator for Formula {
    fn outputs(&self) -> usize {
        self.outputs.len()
    }

    /// The earliest bar that can have a value (it may come later, as after a division by zero).
    fn warmup(&self) -> usize {
        self.warmup
    }

    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        let v = &mut self.values;
        for i in 0..self.steps.len() {
            let (done, rest) = self.steps.split_at_mut(i);
            let x = match &mut rest[0] {
                Step::Const(c) => *c,
                Step::Field(f) => f.of(bar),
                Step::TrueRange(prev) => {
                    let tr = true_range(bar.high, bar.low, *prev);
                    *prev = bar.close;
                    tr
                }
                Step::Other(o, f) => o.at(bar.time, *f),
                Step::Un(u, a) => u.of(v[*a]),
                Step::Bin(b, x, y) => b.of(v[*x], v[*y]),
                Step::If(c, a, b) => {
                    if v[*c].is_nan() {
                        f64::NAN
                    } else if v[*c] != 0.0 {
                        v[*a]
                    } else {
                        v[*b]
                    }
                }
                Step::Nz(a, b) => {
                    if v[*a].is_nan() {
                        v[*b]
                    } else {
                        v[*a]
                    }
                }
                Step::Back(a, ring, at) => {
                    let old = ring[*at];
                    ring[*at] = v[*a];
                    *at = (*at + 1) % ring.len();
                    old
                }
                Step::Sma(a, s) => s.next(v[*a]),
                Step::Smooth(a, s) => s.next(v[*a]),
                Step::Wma(a, s) => s.next(v[*a]),
                Step::High(a, e) | Step::Low(a, e) if v[*a].is_nan() => {
                    let _ = e;
                    f64::NAN
                }
                Step::High(a, e) => e.next(v[*a], v[*a]).0,
                Step::Low(a, e) => e.next(v[*a], v[*a]).1,
                Step::Over(f, a, w) => {
                    if v[*a].is_nan() {
                        f64::NAN
                    } else {
                        w.push(v[*a]);
                        f.of(w)
                    }
                }
                Step::Weighted(a, w, weights) => {
                    if v[*a].is_nan() {
                        f64::NAN
                    } else {
                        w.push(v[*a]);
                        if w.full() {
                            w.iter().zip(weights.iter()).map(|(x, k)| x * k).sum()
                        } else {
                            f64::NAN
                        }
                    }
                }
                Step::Corr(a, b, x, y) => {
                    if v[*a].is_nan() || v[*b].is_nan() {
                        f64::NAN
                    } else {
                        x.push(v[*a]);
                        y.push(v[*b]);
                        correlation(x, y)
                    }
                }
                Step::Beta(a, b, x, y) => {
                    if v[*a].is_nan() || v[*b].is_nan() {
                        f64::NAN
                    } else {
                        x.push(v[*a]);
                        y.push(v[*b]);
                        let (my, sd) = (y.mean(), Over::StDev.of(y));
                        let n = y.period() as f64;
                        let mx = x.mean();
                        let both = x.iter().zip(y.iter());
                        both.map(|(p, q)| (p - mx) * (q - my)).sum::<f64>() / (n * sd * sd)
                    }
                }
                Step::Cum(a, sum) => {
                    if v[*a].is_nan() {
                        f64::NAN
                    } else {
                        *sum += v[*a];
                        *sum
                    }
                }
                Step::Since(a, n) => {
                    *n = if v[*a].is_finite() && v[*a] != 0.0 {
                        0.0
                    } else {
                        *n + 1.0
                    };
                    *n
                }
                Step::Prev(slot) => self.slots[*slot],
                Step::Recur { slot, start, next } => {
                    let x = if self.slots[*slot].is_nan() {
                        v[*start]
                    } else {
                        v[*next]
                    };
                    // A gap doesn't forget what came before it.
                    if x.is_finite() {
                        self.slots[*slot] = x;
                    }
                    x
                }
                Step::Run(ind, from, outs) => {
                    let b = from.map_or(*bar, |a| Bar {
                        open: v[a],
                        high: v[a],
                        low: v[a],
                        close: v[a],
                        ..*bar
                    });
                    if b.close.is_nan() {
                        outs.fill(f64::NAN);
                    } else {
                        ind.0.update(&b, outs);
                    }
                    f64::NAN
                }
                Step::Output(run, k) => match &done[*run] {
                    Step::Run(_, _, outs) => outs[*k],
                    _ => f64::NAN,
                },
            };
            v[i] = if x.is_finite() { x } else { f64::NAN };
        }
        for (o, &i) in out.iter_mut().zip(&self.outputs) {
            *o = v[i];
        }
    }

    fn boxed_clone(&self) -> Box<dyn Indicator> {
        Box::new(self.clone())
    }
}

fn correlation(x: &Window, y: &Window) -> f64 {
    if !x.full() {
        return f64::NAN;
    }
    let (mx, my) = (x.mean(), y.mean());
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y.iter()) {
        xy += (a - mx) * (b - my);
        xx += (a - mx) * (a - mx);
        yy += (b - my) * (b - my);
    }
    // Flat prices leave only rounding error, which has no direction.
    let n = x.period() as f64;
    if xx <= 1e-20 * mx * mx * n || yy <= 1e-20 * my * my * n {
        return f64::NAN;
    }
    (xy / (xx * yy).sqrt()).clamp(-1.0, 1.0)
}

// ---- From text to steps ----

/// What a formula turned into.
pub struct Program {
    pub formula: Formula,
    /// Other symbols it reads, as written.
    pub symbols: Vec<String>,
    /// A name per line drawn: its text.
    pub names: Vec<String>,
    /// Whether its values are prices of the charted symbol, so it can lie over them.
    pub on_price: bool,
}

/// Looks up another symbol's bars by the name in the formula.
pub type Lookup<'a> = &'a dyn Fn(&str) -> Option<Arc<Other>>;

/// Compile `text`. `params` are the values of `$1`, `$2`, …. A symbol `lookup` doesn't know
/// (yet) gives gaps, and is listed in [`Program::symbols`].
pub fn compile(text: &str, params: &[f64], lookup: Lookup) -> Res<Program> {
    compile_field(text, params, lookup, Field::Close)
}

/// The same, with a symbol's name alone meaning its `bare` price rather than its close.
pub fn compile_field(text: &str, params: &[f64], lookup: Lookup, bare: Field) -> Res<Program> {
    let mut b = Builder {
        params: params.to_vec(),
        lookup,
        steps: Vec::new(),
        about: Vec::new(),
        known: HashMap::new(),
        slots: 0,
        symbols: Vec::new(),
        source: None,
        prev: Vec::new(),
        calls: 0,
        bare,
    };
    let (outs, names) = b.program(text)?;
    if outs.len() > MAX_OUTPUTS {
        return fail(0, format!("at most {MAX_OUTPUTS} lines at once"));
    }
    if outs.iter().all(|&o| matches!(b.steps[o], Step::Const(_))) {
        return fail(
            0,
            "there is nothing to draw: use a price, an indicator or a symbol",
        );
    }
    let on_price = outs.iter().all(|&o| b.about[o].price);
    let warmup = outs.iter().map(|&o| b.about[o].warm).min().unwrap_or(0);
    Ok(Program {
        on_price,
        names,
        symbols: b.symbols,
        formula: Formula {
            values: vec![f64::NAN; b.steps.len()],
            slots: vec![f64::NAN; b.slots],
            steps: b.steps,
            outputs: outs,
            warmup,
        },
    })
}

/// Bars worked out from other symbols (`NIFTY / BANKNIFTY`): the formula of their opens,
/// highs, lows and closes, at the times of the first symbol. High and low take in all four.
pub fn combine(text: &str, lookup: Lookup) -> Res<Bars> {
    let mut lines = Vec::new();
    let mut times = Vec::new();
    for f in [Field::Open, Field::High, Field::Low, Field::Close] {
        let p = compile_field(text, &[], lookup, f)?;
        let Some(first) = p.symbols.first() else {
            return fail(0, "name at least one symbol");
        };
        if let Some(gone) = p.symbols.iter().find(|s| lookup(s).is_none()) {
            return fail(0, format!("there is no symbol '{gone}'"));
        }
        let first = lookup(first).expect("checked above");
        if times.is_empty() {
            times = first.times();
        }
        let mut run = p.formula;
        let mut out = vec![f64::NAN; run.outputs()];
        // Prices without a symbol are the first symbol's.
        lines.push(
            times
                .iter()
                .map(|&time| {
                    let bar = Bar {
                        time,
                        open: first.at(time, Field::Open),
                        high: first.at(time, Field::High),
                        low: first.at(time, Field::Low),
                        close: first.at(time, Field::Close),
                        volume: first.at(time, Field::Volume),
                    };
                    run.update(&bar, &mut out);
                    out[0]
                })
                .collect::<Vec<f64>>(),
        );
    }
    let mut bars = Bars::default();
    for (i, &t) in times.iter().enumerate() {
        let v: [f64; 4] = std::array::from_fn(|k| lines[k][i]);
        if v.iter().all(|x| x.is_finite()) {
            let hi = v.iter().copied().fold(f64::MIN, f64::max);
            let lo = v.iter().copied().fold(f64::MAX, f64::min);
            bars.push(t, v[0], hi, lo, v[3], 0.0);
        }
    }
    if bars.is_empty() {
        return fail(0, "these symbols have no bars at the same times");
    }
    Ok(bars)
}

/// Everything a formula may call, for the formula bar: name, arguments, meaning.
pub const FUNCTIONS: &[(&str, &str, &str)] = &[
    ("sma", "x, n", "Simple average of the last n values"),
    ("ema", "x, n", "Exponential average"),
    ("rma", "x, n", "Wilder's average, as in RSI and ATR"),
    ("wma", "x, n", "Weighted average, newest heaviest"),
    ("alma", "x, n, offset, sigma", "Arnaud Legoux average"),
    ("sum", "x, n", "Sum of the last n values"),
    ("highest", "x, n", "Highest of the last n values"),
    ("lowest", "x, n", "Lowest of the last n values"),
    ("sincehigh", "x, n", "Bars since the highest of the last n"),
    ("sincelow", "x, n", "Bars since the lowest of the last n"),
    ("stdev", "x, n", "Standard deviation"),
    ("dev", "x, n", "Mean distance from the average"),
    ("median", "x, n", "Middle value of the last n"),
    (
        "linreg",
        "x, n",
        "End of the straight line fitted to the last n",
    ),
    ("slope", "x, n", "Slope of that line, per bar"),
    ("rsquared", "x, n", "How well that line fits, 0 to 1"),
    (
        "percentrank",
        "x, n",
        "Percent of the last n values not above this one",
    ),
    (
        "correlation",
        "x, y, n",
        "How closely two series move together, -1 to 1",
    ),
    ("change", "x, n", "x less its value n bars ago"),
    ("roc", "x, n", "Change over n bars, in percent"),
    ("ref", "x, n", "The value n bars ago, like x[n]"),
    ("cross", "a, b", "1 where a crosses b"),
    ("crossover", "a, b", "1 where a crosses above b"),
    ("crossunder", "a, b", "1 where a crosses below b"),
    ("barssince", "x", "Bars since x was last true"),
    ("cum", "x", "Running total"),
    ("if", "test, a, b", "a where the test is true, else b"),
    ("nz", "x, y", "y (or 0) where x is unknown"),
    ("min", "a, b, …", "Smallest"),
    ("max", "a, b, …", "Largest"),
    ("abs", "x", "Without its sign"),
    ("sqrt", "x", "Square root"),
    ("ln", "x", "Natural logarithm"),
    ("log10", "x", "Logarithm to base 10"),
    ("exp", "x", "e to the power x"),
    ("sign", "x", "-1, 0 or 1"),
    ("round", "x", "Nearest whole number"),
    ("floor", "x", "Next lower whole number"),
    ("ceil", "x", "Next higher whole number"),
    ("sin", "x", "Sine"),
    ("cos", "x", "Cosine"),
    ("tan", "x", "Tangent"),
    ("atan", "x", "Inverse tangent"),
    ("asin", "x", "Inverse sine"),
    ("acos", "x", "Inverse cosine"),
    ("sinh", "x", "Hyperbolic sine"),
    ("cosh", "x", "Hyperbolic cosine"),
    ("tanh", "x", "Hyperbolic tangent"),
    ("atan2", "y, x", "Angle of the point x, y"),
    (
        "beta",
        "x, index, n",
        "How far x moves for each 1% of the index",
    ),
    (
        "recur",
        "start, next",
        "next may use prev, its own last value",
    ),
];

#[derive(Clone, Copy, Default)]
struct About {
    /// The first bar that can have a value.
    warm: usize,
    /// A price of the charted symbol (a level, not a difference).
    price: bool,
}

struct Builder<'a> {
    params: Vec<f64>,
    lookup: Lookup<'a>,
    steps: Vec<Step>,
    about: Vec<About>,
    /// Steps by what they work out, so that nothing is worked out twice.
    known: HashMap<String, usize>,
    slots: usize,
    symbols: Vec<String>,
    /// Read instead of the bar's prices, inside `rsi(x, 14)` and the like.
    source: Option<usize>,
    /// The steps `prev` stands for, innermost last.
    prev: Vec<usize>,
    calls: usize,
    /// What a symbol's name alone means.
    bare: Field,
}

/// A candlestick pattern (`cdlhammer`): its value at each bar.
fn is_pattern(id: &str) -> bool {
    crate::patterns::KINDS.iter().any(|k| k.id == id)
}

type Vars = HashMap<String, usize>;

impl Builder<'_> {
    fn program(&mut self, text: &str) -> Res<(Vec<usize>, Vec<String>)> {
        let chars: Vec<char> = text.chars().collect();
        let mut p = Parser {
            toks: tokens(text)?,
            i: 0,
            depth: 0,
        };
        let list = p.statements()?;
        let ends: Vec<usize> = list
            .iter()
            .skip(1)
            .map(|s| s.at)
            .chain([chars.len()])
            .collect();
        let mut vars = Vars::new();
        let (mut outs, mut names) = (Vec::new(), Vec::new());
        let mut last = None;
        for (s, end) in list.iter().zip(ends) {
            let id = self.build(&s.value, &vars)?;
            match &s.name {
                Some(n) => {
                    let key = n.to_ascii_lowercase();
                    if Field::parse(&key).is_some() || key == "prev" {
                        return fail(s.at, format!("'{n}' already has a meaning"));
                    }
                    vars.insert(key, id);
                    last = Some((id, n.clone()));
                }
                None => {
                    let t: String = chars[s.at..end].iter().collect();
                    let t = t.trim_end_matches(|c: char| c == ';' || c.is_whitespace());
                    outs.push(id);
                    names.push(t.to_string());
                }
            }
        }
        if outs.is_empty()
            && let Some((id, n)) = last
        {
            outs.push(id);
            names.push(n);
        }
        Ok((outs, names))
    }

    fn push(&mut self, key: String, step: Step, about: About) -> usize {
        if let Some(&i) = self.known.get(&key) {
            return i;
        }
        self.steps.push(step);
        self.about.push(about);
        self.known.insert(key, self.steps.len() - 1);
        self.steps.len() - 1
    }

    fn num(&mut self, v: f64) -> usize {
        self.push(
            format!("#{}", v.to_bits()),
            Step::Const(v),
            About::default(),
        )
    }

    fn value(&self, i: usize) -> Option<f64> {
        match self.steps[i] {
            Step::Const(v) => Some(v),
            _ => None,
        }
    }

    fn field(&mut self, f: Field) -> usize {
        if let Some(s) = self.source
            && f != Field::Volume
        {
            return s;
        }
        let price = f != Field::Volume;
        self.push(format!("{f:?}"), Step::Field(f), About { warm: 0, price })
    }

    fn un(&mut self, u: Un, a: usize) -> usize {
        if let Some(x) = self.value(a) {
            return self.num(u.of(x));
        }
        let about = About {
            price: self.about[a].price && matches!(u, Un::Round | Un::Floor | Un::Ceil | Un::Abs),
            ..self.about[a]
        };
        self.push(format!("{u:?} {a}"), Step::Un(u, a), about)
    }

    fn bin(&mut self, op: Bin, a: usize, b: usize) -> usize {
        if let (Some(x), Some(y)) = (self.value(a), self.value(b)) {
            return self.num(op.of(x, y));
        }
        let (pa, pb) = (self.about[a].price, self.about[b].price);
        let konst = |s: &Self, i| s.value(i).is_some();
        let price = match op {
            Bin::Add => pa || pb,
            Bin::Sub => pa && !pb,
            Bin::Mul => (pa && konst(self, b)) || (pb && konst(self, a)),
            Bin::Div => pa && konst(self, b),
            Bin::Min | Bin::Max => pa && pb,
            _ => false,
        };
        let warm = self.about[a].warm.max(self.about[b].warm);
        self.push(
            format!("{op:?} {a} {b}"),
            Step::Bin(op, a, b),
            About { warm, price },
        )
    }

    fn back(&mut self, a: usize, n: usize) -> usize {
        if n == 0 || self.value(a).is_some() {
            return a;
        }
        let about = About {
            warm: self.about[a].warm + n,
            ..self.about[a]
        };
        self.push(
            format!("back {a} {n}"),
            Step::Back(a, vec![f64::NAN; n], 0),
            about,
        )
    }

    fn choose(&mut self, c: usize, a: usize, b: usize) -> usize {
        // An unknown branch (`na`) doesn't stop the other from being a price.
        let na = |s: &Self, i: usize| s.value(i).is_some_and(f64::is_nan);
        let price = (self.about[a].price || na(self, a))
            && (self.about[b].price || na(self, b))
            && !(na(self, a) && na(self, b));
        let warm = self.about[c].warm;
        self.push(
            format!("if {c} {a} {b}"),
            Step::If(c, a, b),
            About { warm, price },
        )
    }

    /// A step over the last `n` values of `a`.
    fn window(&mut self, name: &str, a: usize, n: usize, step: Step, keeps_price: bool) -> usize {
        let about = About {
            warm: self.about[a].warm + n - 1,
            price: keeps_price && self.about[a].price,
        };
        self.push(format!("{name} {a} {n}"), step, about)
    }

    fn build(&mut self, x: &Ast, vars: &Vars) -> Res<usize> {
        if self.steps.len() > MAX_NODES {
            return fail(x.at, "the formula is too long");
        }
        Ok(match &x.kind {
            Kind::Num(v) => self.num(*v),
            Kind::Param(i) => match self.params.get(*i) {
                Some(&v) => self.num(v),
                None => return fail(x.at, format!("${} has no value", i + 1)),
            },
            Kind::Neg(a) => {
                let (zero, a) = (self.num(0.0), self.build(a, vars)?);
                self.bin(Bin::Sub, zero, a)
            }
            Kind::Not(a) => {
                let a = self.build(a, vars)?;
                self.un(Un::Not, a)
            }
            Kind::Bin(op, a, b) => {
                let (a, b) = (self.build(a, vars)?, self.build(b, vars)?);
                self.bin(*op, a, b)
            }
            Kind::Back(a, n) => {
                let a = self.build(a, vars)?;
                let n = self.bars(n, vars, 0.0)?;
                self.back(a, n)
            }
            Kind::Symbol(s) => self.other(s, self.bare),
            Kind::Name(n) => self.name(n, x.at, vars)?,
            Kind::Member(a, m) => match &a.kind {
                Kind::Symbol(s) => self.symbol_field(s, m, x.at)?,
                Kind::Name(s) if !self.has_meaning(s, vars) => self.symbol_field(s, m, x.at)?,
                Kind::Call(f, args) => self.indicator(f, args, Some(m), x.at, vars)?,
                Kind::Name(s) if crate::def(&s.to_ascii_lowercase()).is_some() => {
                    self.indicator(s, &[], Some(m), x.at, vars)?
                }
                _ => {
                    return fail(
                        x.at,
                        format!("'.{m}' only follows a symbol or an indicator"),
                    );
                }
            },
            Kind::Call(f, args) => self.call(f, args, x.at, vars)?,
        })
    }

    fn symbol_field(&mut self, symbol: &str, field: &str, at: usize) -> Res<usize> {
        match Field::parse(field) {
            Some(f) => Ok(self.other(symbol, f)),
            None => fail(
                at,
                format!("'.{field}' is not one of .open, .high, .low, .close and .volume"),
            ),
        }
    }

    fn other(&mut self, symbol: &str, f: Field) -> usize {
        if !self.symbols.iter().any(|s| s == symbol) {
            self.symbols.push(symbol.to_string());
        }
        let bars = (self.lookup)(symbol).unwrap_or_default();
        self.push(
            format!("other {symbol:?} {f:?}"),
            Step::Other(bars, f),
            About::default(),
        )
    }

    fn has_meaning(&self, name: &str, vars: &Vars) -> bool {
        let n = name.to_ascii_lowercase();
        vars.contains_key(&n)
            || Field::parse(&n).is_some()
            || matches!(name, "o" | "h" | "l" | "c" | "v")
            || matches!(
                n.as_str(),
                "hl2" | "hlc3" | "ohlc4" | "tr" | "na" | "pi" | "prev" | "true" | "false"
            )
            || crate::def(&n).is_some()
            || is_pattern(&n)
    }

    fn name(&mut self, name: &str, at: usize, vars: &Vars) -> Res<usize> {
        let n = name.to_ascii_lowercase();
        if let Some(&v) = vars.get(&n) {
            return Ok(v);
        }
        if let Some(f) = Field::parse(&n) {
            return Ok(self.field(f));
        }
        // Single letters only in lower case, so that they don't hide symbols.
        let short = match name {
            "o" => Some(Field::Open),
            "h" => Some(Field::High),
            "l" => Some(Field::Low),
            "c" => Some(Field::Close),
            "v" => Some(Field::Volume),
            _ => None,
        };
        if let Some(f) = short {
            return Ok(self.field(f));
        }
        let mean = |b: &mut Self, fields: &[Field]| {
            let ids: Vec<usize> = fields.iter().map(|&f| b.field(f)).collect();
            if ids.iter().all(|&i| i == ids[0]) {
                return ids[0];
            }
            let sum = ids[1..].iter().fold(ids[0], |a, &i| b.bin(Bin::Add, a, i));
            let k = b.num(fields.len() as f64);
            b.bin(Bin::Div, sum, k)
        };
        use Field::*;
        Ok(match n.as_str() {
            "hl2" => mean(self, &[High, Low]),
            "hlc3" => mean(self, &[High, Low, Close]),
            "ohlc4" => mean(self, &[Open, High, Low, Close]),
            "tr" => match self.source {
                Some(s) => {
                    let p = self.back(s, 1);
                    let d = self.bin(Bin::Sub, s, p);
                    self.un(Un::Abs, d)
                }
                None => self.push(
                    "tr".into(),
                    Step::TrueRange(f64::NAN),
                    About {
                        warm: 1,
                        price: false,
                    },
                ),
            },
            "na" => self.num(f64::NAN),
            "pi" => self.num(std::f64::consts::PI),
            "true" => self.num(1.0),
            "false" => self.num(0.0),
            "prev" => match self.prev.last() {
                Some(&p) => p,
                None => return fail(at, "'prev' only works inside recur(start, next)"),
            },
            _ if crate::def(&n).is_some() || is_pattern(&n) => {
                self.indicator(&n, &[], None, at, vars)?
            }
            _ => self.other(name, self.bare),
        })
    }

    /// A number of bars, which can't change from bar to bar.
    fn bars(&mut self, x: &Ast, vars: &Vars, min: f64) -> Res<usize> {
        let i = self.build(x, vars)?;
        match self.value(i) {
            Some(v) if v.is_finite() && v.round() >= min && v <= MAX_PERIOD => {
                Ok(v.round() as usize)
            }
            Some(_) => fail(
                x.at,
                format!("the number of bars must be from {min} to {MAX_PERIOD}"),
            ),
            None => fail(x.at, "the number of bars must be a fixed number"),
        }
    }

    fn call(&mut self, name: &str, args: &[Ast], at: usize, vars: &Vars) -> Res<usize> {
        let f = name.to_ascii_lowercase();
        let count = |lo: usize, hi: usize| -> Res<()> {
            if (lo..=hi).contains(&args.len()) {
                return Ok(());
            }
            let how = FUNCTIONS
                .iter()
                .find(|x| x.0 == f)
                .map_or(String::new(), |x| format!(": {}({})", x.0, x.1));
            fail(at, format!("{f} has the wrong number of values{how}"))
        };
        if let Some(u) = Un::parse(&f) {
            count(1, 1)?;
            let a = self.build(&args[0], vars)?;
            return Ok(self.un(u, a));
        }
        if matches!(
            f.as_str(),
            "sma" | "ema" | "rma" | "wma" | "highest" | "lowest" | "change" | "roc" | "ref"
        ) || Over::parse(&f).is_some()
        {
            // With only a number of bars, it reads the obvious price.
            let alone = if args.len() == 1 {
                let i = self.build(&args[0], vars)?;
                self.value(i).is_some()
            } else {
                false
            };
            let single = matches!(f.as_str(), "change" | "roc" | "ref");
            count(if alone || single { 1 } else { 2 }, 2)?;
            let a = if alone {
                self.field(match f.as_str() {
                    "highest" | "sincehigh" => Field::High,
                    "lowest" | "sincelow" => Field::Low,
                    _ => Field::Close,
                })
            } else {
                self.build(&args[0], vars)?
            };
            let n = match (alone, args.get(1)) {
                (true, _) => self.bars(&args[0], vars, 1.0)?,
                (_, Some(n)) => self.bars(n, vars, 1.0)?,
                _ => 1,
            };
            return Ok(match f.as_str() {
                "sma" => self.window("sma", a, n, Step::Sma(a, Sma::new(n)), true),
                "ema" => self.window("ema", a, n, Step::Smooth(a, Smooth::ema(n)), true),
                "rma" => self.window("rma", a, n, Step::Smooth(a, Smooth::wilder(n)), true),
                "wma" => self.window("wma", a, n, Step::Wma(a, Wma::new(n)), true),
                "highest" => self.window("high", a, n, Step::High(a, Extremes::new(n)), true),
                "lowest" => self.window("low", a, n, Step::Low(a, Extremes::new(n)), true),
                "ref" => self.back(a, n),
                "change" => {
                    let b = self.back(a, n);
                    self.bin(Bin::Sub, a, b)
                }
                "roc" => {
                    let b = self.back(a, n);
                    let d = self.bin(Bin::Sub, a, b);
                    let r = self.bin(Bin::Div, d, b);
                    let k = self.num(100.0);
                    self.bin(Bin::Mul, r, k)
                }
                _ => {
                    let o = Over::parse(&f).expect("checked above");
                    // Compared with the n values before it.
                    let n = if o == Over::Rank { n + 1 } else { n };
                    let keeps = matches!(o, Over::Median | Over::LinReg);
                    self.window(&f, a, n, Step::Over(o, a, Window::new(n)), keeps)
                }
            });
        }
        Ok(match f.as_str() {
            "correlation" => {
                count(3, 3)?;
                let (a, b) = (self.build(&args[0], vars)?, self.build(&args[1], vars)?);
                let n = self.bars(&args[2], vars, 2.0)?;
                let warm = self.about[a].warm.max(self.about[b].warm) + n - 1;
                self.push(
                    format!("corr {a} {b} {n}"),
                    Step::Corr(a, b, Window::new(n), Window::new(n)),
                    About { warm, price: false },
                )
            }
            "beta" => {
                count(3, 3)?;
                let mut returns = Vec::new();
                for x in &args[..2] {
                    let a = self.build(x, vars)?;
                    let b = self.back(a, 1);
                    returns.push(self.bin(Bin::Div, a, b));
                }
                let (a, b) = (returns[0], returns[1]);
                let n = self.bars(&args[2], vars, 2.0)?;
                let warm = self.about[a].warm.max(self.about[b].warm) + n - 1;
                self.push(
                    format!("beta {a} {b} {n}"),
                    Step::Beta(a, b, Window::new(n), Window::new(n)),
                    About { warm, price: false },
                )
            }
            "alma" => {
                count(2, 4)?;
                let a = self.build(&args[0], vars)?;
                let n = self.bars(&args[1], vars, 1.0)?;
                let mut fixed = |i: usize, default: f64| -> Res<f64> {
                    let Some(x) = args.get(i) else {
                        return Ok(default);
                    };
                    let v = self.build(x, vars)?;
                    self.value(v)
                        .map_or_else(|| fail(x.at, "this must be a fixed number"), Ok)
                };
                let (offset, sigma) = (fixed(2, 0.85)?, fixed(3, 6.0)?);
                let m = offset * (n as f64 - 1.0);
                let s = n as f64 / sigma.max(1e-6);
                let w: Vec<f64> = (0..n)
                    .map(|i| (-(i as f64 - m).powi(2) / (2.0 * s * s)).exp())
                    .collect();
                let total: f64 = w.iter().sum();
                let w: Arc<[f64]> = w.iter().map(|x| x / total).collect();
                self.window(
                    &format!("alma {offset} {sigma}"),
                    a,
                    n,
                    Step::Weighted(a, Window::new(n), w),
                    true,
                )
            }
            "min" | "max" => {
                count(2, 20)?;
                let op = if f == "min" { Bin::Min } else { Bin::Max };
                let mut a = self.build(&args[0], vars)?;
                for x in &args[1..] {
                    let b = self.build(x, vars)?;
                    a = self.bin(op, a, b);
                }
                a
            }
            "atan2" => {
                count(2, 2)?;
                let (a, b) = (self.build(&args[0], vars)?, self.build(&args[1], vars)?);
                self.bin(Bin::Atan2, a, b)
            }
            "if" | "iff" => {
                count(3, 3)?;
                let c = self.build(&args[0], vars)?;
                let (a, b) = (self.build(&args[1], vars)?, self.build(&args[2], vars)?);
                self.choose(c, a, b)
            }
            "nz" => {
                count(1, 2)?;
                let a = self.build(&args[0], vars)?;
                let b = match args.get(1) {
                    Some(x) => self.build(x, vars)?,
                    None => self.num(0.0),
                };
                let about = About {
                    warm: self.about[b].warm.min(self.about[a].warm),
                    price: self.about[a].price && self.about[b].price,
                };
                self.push(format!("nz {a} {b}"), Step::Nz(a, b), about)
            }
            "cross" | "crossover" | "crossunder" => {
                count(2, 2)?;
                let (a, b) = (self.build(&args[0], vars)?, self.build(&args[1], vars)?);
                let (pa, pb) = (self.back(a, 1), self.back(b, 1));
                let mut one = |now: Bin, before: Bin| {
                    let x = self.bin(now, a, b);
                    let y = self.bin(before, pa, pb);
                    self.bin(Bin::And, x, y)
                };
                match f.as_str() {
                    "crossover" => one(Bin::Gt, Bin::Le),
                    "crossunder" => one(Bin::Lt, Bin::Ge),
                    _ => {
                        let (x, y) = (one(Bin::Gt, Bin::Le), one(Bin::Lt, Bin::Ge));
                        self.bin(Bin::Or, x, y)
                    }
                }
            }
            "cum" | "barssince" => {
                count(1, 1)?;
                let a = self.build(&args[0], vars)?;
                let about = About {
                    price: false,
                    ..self.about[a]
                };
                let step = if f == "cum" {
                    Step::Cum(a, 0.0)
                } else {
                    Step::Since(a, f64::NAN)
                };
                self.push(format!("{f} {a}"), step, about)
            }
            "recur" => {
                count(2, 2)?;
                let start = self.build(&args[0], vars)?;
                let slot = self.slots;
                self.slots += 1;
                let about = self.about[start];
                let p = self.push(format!("prev {slot}"), Step::Prev(slot), about);
                self.prev.push(p);
                let next = self.build(&args[1], vars);
                self.prev.pop();
                self.push(
                    format!("recur {slot}"),
                    Step::Recur {
                        slot,
                        start,
                        next: next?,
                    },
                    about,
                )
            }
            _ => self.indicator(name, args, None, at, vars)?,
        })
    }

    /// An indicator of the catalogue: `rsi(14)`, `rsi(volume, 14)`, `macd(12, 26, 9).signal`.
    fn indicator(
        &mut self,
        name: &str,
        args: &[Ast],
        output: Option<&str>,
        at: usize,
        vars: &Vars,
    ) -> Res<usize> {
        let id = name.to_ascii_lowercase();
        if args.is_empty()
            && output.is_none()
            && let Some(p) = crate::patterns::Pattern::new(&id)
        {
            let warm = p.warmup();
            let run = self.push(
                format!("run {id}"),
                Step::Run(Inner(Box::new(p)), None, vec![f64::NAN]),
                About::default(),
            );
            return Ok(self.push(
                format!("run {id} .0"),
                Step::Output(run, 0),
                About { warm, price: false },
            ));
        }
        let Some(d) = crate::def(&id) else {
            return fail(at, format!("there is no function or indicator '{name}'"));
        };
        self.calls += 1;
        if self.calls > 200 {
            return fail(at, "the formula is too long");
        }
        let mut given = Vec::new();
        for a in args {
            given.push(self.build(a, vars)?);
        }
        // A first value that changes from bar to bar is what to compute it from.
        let from = given
            .first()
            .copied()
            .filter(|&i| self.value(i).is_none())
            .or(self.source);
        let own = usize::from(given.first().is_some_and(|&i| self.value(i).is_none()));
        let mut params = Vec::new();
        for (i, a) in given.iter().zip(args).skip(own) {
            match self.value(*i) {
                Some(v) => params.push(v),
                None => return fail(a.at, format!("the settings of {id} must be fixed numbers")),
            }
        }
        if params.len() > d.params.len() {
            let names: Vec<&str> = d.params.iter().map(|p| p.name).collect();
            return fail(
                at,
                match names.is_empty() {
                    true => format!("{id} has no settings"),
                    false => format!("{id} has fewer settings: {}", names.join(", ")),
                },
            );
        }
        let plain = |s: &str| -> String {
            s.replace('+', "plus")
                .replace('-', "minus")
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase()
        };
        let k = match output {
            Some(o) => match d.outputs.iter().position(|x| plain(x.name) == plain(o)) {
                Some(k) => k,
                None => {
                    let names: Vec<String> = d
                        .outputs
                        .iter()
                        .map(|x| format!(".{}", plain(x.name)))
                        .collect();
                    return fail(at, format!("{id} has {}", names.join(", ")));
                }
            },
            // The line it is named after, else the first.
            None => d
                .outputs
                .iter()
                .position(|x| plain(x.name) == plain(&id))
                .unwrap_or(0),
        };
        let params = d.settings(&params);
        if !d.formula.is_empty() {
            let outer = (
                std::mem::replace(&mut self.params, params),
                std::mem::replace(&mut self.source, from),
                std::mem::take(&mut self.prev),
            );
            let built = self.program(d.formula);
            (self.params, self.source, self.prev) = outer;
            return match built {
                Ok((outs, _)) => Ok(outs[k]),
                Err(e) => fail(at, format!("{id}: {}", e.message)),
            };
        }
        let ind = crate::create(d.id, &params).map_err(|message| Error { at, message })?;
        let warm = ind.warmup() + from.map_or(0, |i| self.about[i].warm);
        let key = format!("run {id} {params:?} {from:?}");
        let run = self.push(
            key.clone(),
            Step::Run(Inner(ind), from, vec![f64::NAN; d.outputs.len()]),
            About::default(),
        );
        Ok(self.push(
            format!("{key} .{k}"),
            Step::Output(run, k),
            About {
                warm,
                price: d.overlay && from.is_none_or(|i| self.about[i].price),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Live, batch, catalog, create};
    use speedycharts_model::synthetic;

    fn none(_: &str) -> Option<Arc<Other>> {
        None
    }

    fn run(text: &str, b: &Bars) -> Vec<Vec<f64>> {
        let p = compile(text, &[], &none).unwrap_or_else(|e| panic!("{text}: {e}"));
        batch(Box::new(p.formula), b)
    }

    fn error(text: &str) -> String {
        match compile(text, &[], &none) {
            Ok(_) => panic!("{text} compiled"),
            Err(e) => e.to_string(),
        }
    }

    fn same(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!(
                (x.is_nan() && y.is_nan()) || (x - y).abs() <= 1e-9 * x.abs().max(1.0),
                "bar {i}: {x} and {y}"
            );
        }
    }

    #[test]
    fn arithmetic_binds_as_in_school() {
        let b = synthetic::daily(5, 100.0, 1);
        let at = |t: &str| run(&format!("0 * close + ({t})"), &b)[0][4];
        for (t, want) in [
            ("1 + 2 * 3", 7.0),
            ("(1 + 2) * 3", 9.0),
            ("2 ^ 3 ^ 2", 512.0),
            ("-2 ^ 2", -4.0),
            ("10 - 4 - 3", 3.0),
            ("12 / 3 / 2", 2.0),
            ("2 * -3", -6.0),
            ("7 % 4", 3.0),
            ("1 < 2 and 3 < 2", 0.0),
            ("1 < 2 or 3 < 2", 1.0),
            ("not 1 > 2", 1.0),
            ("not (1 > 2) and 1 > 2", 0.0),
            ("1 + 1 == 2", 1.0),
            ("if(2 > 1, 5, 6)", 5.0),
            ("max(1, 5, 3) - min(4, 2)", 3.0),
            (".5 + 1", 1.5),
        ] {
            assert_eq!(at(t), want, "{t}");
        }
    }

    #[test]
    fn functions_equal_the_indicators() {
        let b = synthetic::daily(400, 100.0, 7);
        let ind = |id: &str, p: &[f64]| batch(create(id, p).unwrap(), &b);
        same(&run("ema(9)", &b)[0], &ind("ema", &[9.0])[0]);
        same(&run("RSI(14)", &b)[0], &ind("rsi", &[14.0])[0]);
        same(&run("rsi(close, 14)", &b)[0], &ind("rsi", &[14.0])[0]);
        same(&run("macd", &b)[0], &ind("macd", &[])[1]);
        same(&run("macd(12, 26, 9).signal", &b)[0], &ind("macd", &[])[2]);
        same(&run("macd.histogram", &b)[0], &ind("macd", &[])[0]);
        same(&run("adx(14).minusdi", &b)[0], &ind("adx", &[])[2]);
        let bb = run("sma(20) + 2 * stdev(20); sma(20) - 2 * stdev(20)", &b);
        same(&bb[0], &ind("bollinger", &[])[1]);
        same(&bb[1], &ind("bollinger", &[])[2]);
        // From another line, as `On` does it.
        let on = crate::indicators::On::new(
            create("rsi", &[]).unwrap(),
            0,
            create("ema", &[9.0]).unwrap(),
        );
        same(&run("ema(rsi(14), 9)", &b)[0], &batch(Box::new(on), &b)[0]);
        same(
            &run("tema(volume, 5)", &b)[0],
            &run(
                "a = ema(volume, 5); b = ema(a, 5); 3*a - 3*b + ema(b, 5)",
                &b,
            )[0],
        );
        assert!(run("cdldoji", &b)[0].contains(&100.0));
    }

    #[test]
    fn looks_back_and_remembers() {
        let mut b = Bars::default();
        for (i, c) in [1.0, 2.0, 4.0, 3.0, 5.0].into_iter().enumerate() {
            b.push(i as i64 * 60, c, c, c, c, 10.0);
        }
        let n = f64::NAN;
        same(&run("close[2]", &b)[0], &[n, n, 1.0, 2.0, 4.0]);
        same(&run("change(close)", &b)[0], &[n, 1.0, 2.0, -1.0, 2.0]);
        same(&run("cum(close)", &b)[0], &[1.0, 3.0, 7.0, 10.0, 15.0]);
        same(
            &run("recur(close, max(prev, close))", &b)[0],
            &[1.0, 2.0, 4.0, 4.0, 5.0],
        );
        same(
            &run("crossover(close, 3.5)", &b)[0],
            &[n, 0.0, 1.0, 0.0, 1.0],
        );
        same(&run("barssince(close > 3)", &b)[0], &[n, n, 0.0, 1.0, 0.0]);
        same(&run("sincehigh(close, 3)", &b)[0], &[n, n, 0.0, 1.0, 0.0]);
        same(
            &run("percentrank(close, 2)", &b)[0],
            &[n, n, 100.0, 50.0, 100.0],
        );
        same(
            &run("1 / (close - 4)", &b)[0],
            &[-1.0 / 3.0, -0.5, n, -1.0, 1.0],
        );
        same(&run("nz(close[3], 9)", &b)[0], &[9.0, 9.0, 9.0, 1.0, 2.0]);
    }

    #[test]
    fn other_symbols_are_matched_by_time() {
        let day = 86_400;
        let mut a = Bars::default();
        let mut b = Bars::default();
        for i in 0..6 {
            a.push(i * day, 10.0, 10.0, 10.0, 10.0 + i as f64, 1.0);
            // Stamped at another hour, and with a day missing.
            if i != 3 {
                b.push(i * day + 19_800, 4.0, 5.0, 3.0, 2.0, 1.0);
            }
        }
        let b = Arc::new(Other::new(b));
        let look = |s: &str| (s == "NSE:TCS" || s == "NIFTY 50").then(|| b.clone());
        let p = compile("close / NSE:TCS; \"NIFTY 50\".high; GONE + 1", &[], &look).unwrap();
        assert_eq!(p.symbols, ["NSE:TCS", "NIFTY 50", "GONE"]);
        assert_eq!(
            p.names,
            ["close / NSE:TCS", "\"NIFTY 50\".high", "GONE + 1"]
        );
        let v = batch(Box::new(p.formula), &a);
        same(&v[0], &[5.0, 5.5, 6.0, 6.5, 7.0, 7.5]);
        assert_eq!(v[1][0], 5.0);
        assert!(v[2].iter().all(|x| x.is_nan()));
        let c = compile(
            "correlation(close, close * 2, 3); beta(close, close, 3)",
            &[],
            &none,
        );
        let v = batch(Box::new(c.unwrap().formula), &a);
        assert!((v[0][5] - 1.0).abs() < 1e-9 && (v[1][5] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn combines_symbols_into_bars() {
        let (mut a, mut b) = (Bars::default(), Bars::default());
        for i in 0..4 {
            a.push(i * 60, 10.0, 20.0, 8.0, 16.0, 5.0);
            if i > 0 {
                b.push(i * 60, 2.0, 5.0, 1.0, 4.0, 5.0);
            }
        }
        let (a, b) = (Arc::new(Other::new(a)), Arc::new(Other::new(b)));
        let look = |s: &str| match s {
            "A" => Some(a.clone()),
            "B" => Some(b.clone()),
            _ => None,
        };
        let r = combine("A / B", &look).unwrap();
        assert_eq!(r.time, [60, 120, 180]);
        // 10/2, 20/5, 8/1, 16/4.
        assert_eq!(
            (r.open[0], r.high[0], r.low[0], r.close[0]),
            (5.0, 8.0, 4.0, 4.0)
        );
        assert!(combine("A / GONE", &look).is_err());
        assert!(combine("close * 2", &look).is_err());
        // New bars reach a formula that is already running.
        let mut tail = Bars::default();
        tail.push(180, 2.0, 5.0, 1.0, 8.0, 5.0);
        b.update(&tail);
        assert_eq!(combine("A / B", &look).unwrap().close, [4.0, 4.0, 2.0]);
    }

    #[test]
    fn knows_what_lies_on_the_price() {
        let on = |t: &str| compile(t, &[], &none).unwrap().on_price;
        for t in [
            "ema(close, 9)",
            "sma(20) + 2 * stdev(20)",
            "highest(high, 20)",
            "hl2",
            "bollinger(20).upper",
            "supertrend",
            "if(close > open, high, na)",
            "sma(20); ema(50)",
        ] {
            assert!(on(t), "{t}");
        }
        for t in [
            "rsi(14)",
            "close - open",
            "TCS / INFY",
            "close / TCS",
            "volume",
            "ema(9) - ema(21)",
            "atr(14)",
            "ema(rsi(14), 9)",
            "sma(20); rsi(14)",
            "close > open",
        ] {
            assert!(!on(t), "{t}");
        }
    }

    #[test]
    fn says_what_is_wrong_and_where() {
        for (t, want) in [
            ("", "the formula is empty (at character 1)"),
            ("sma(close, 20", "')' is missing (at character 14)"),
            (
                "close +",
                "something is missing at the end (at character 8)",
            ),
            (
                "close close",
                "an operator or ';' is missing (at character 7)",
            ),
            (
                "smma2(close)",
                "there is no function or indicator 'smma2' (at character 1)",
            ),
            ("close & 1", "'&' is not understood here (at character 7)"),
            (
                "ema(close, volume)",
                "the number of bars must be a fixed number (at character 12)",
            ),
            (
                "sma(close, 0)",
                "the number of bars must be from 1 to 5000 (at character 12)",
            ),
            (
                "5 + 3",
                "there is nothing to draw: use a price, an indicator or a symbol (at character 1)",
            ),
            (
                "macd.color",
                "macd has .histogram, .macd, .signal (at character 5)",
            ),
            (
                "rsi(14, 2)",
                "rsi has fewer settings: Period (at character 1)",
            ),
            (
                "prev + 1",
                "'prev' only works inside recur(start, next) (at character 1)",
            ),
            (
                "abs(close, 2)",
                "abs has the wrong number of values: abs(x) (at character 1)",
            ),
            (
                "close = 3",
                "'close' already has a meaning (at character 1)",
            ),
        ] {
            assert_eq!(error(t), want, "{t}");
        }
        // Too much, but no hang or overflow.
        error(&"(".repeat(10_000));
        error(&"-".repeat(10_000));
        error(&"not ".repeat(10_000));
        let long: Vec<String> = (1..3000).map(|i| format!("close[{i}]")).collect();
        error(&long.join("+"));
    }

    #[test]
    fn every_listed_function_exists() {
        for (name, args, _) in FUNCTIONS {
            let args: Vec<&str> = args
                .split(", ")
                .map(|a| match a {
                    "n" => "5",
                    "offset" => "0.85",
                    "sigma" => "6",
                    "…" => "low",
                    "next" => "prev + 1",
                    _ => "close",
                })
                .collect();
            let text = format!("{name}({})", args.join(", "));
            assert!(compile(&text, &[], &none).is_ok(), "{text}");
        }
    }

    #[test]
    fn the_catalogue_reads_no_symbols_and_names_its_lines() {
        for d in catalog().iter().filter(|d| !d.formula.is_empty()) {
            let p = compile(d.formula, &d.settings(&[]), &none)
                .unwrap_or_else(|e| panic!("{}: {e}", d.id));
            assert!(p.symbols.is_empty(), "{}: {:?}", d.id, p.symbols);
            assert_eq!(p.names.len(), d.outputs.len(), "{}", d.id);
        }
    }

    #[test]
    fn a_formula_never_repaints() {
        let b = synthetic::daily(300, 100.0, 5);
        let make = || {
            let t = "recur(close, 0.9 * prev + 0.1 * close); macd.signal; wma(rsi(5), 7)[2]; cum(volume)";
            Box::new(compile(t, &[], &none).unwrap().formula)
        };
        let mut live = Live::new(make());
        for i in 0..b.len() {
            let bar = Bar::of(&b, i);
            live.push(&Bar {
                close: bar.open,
                volume: 1.0,
                ..bar
            });
            live.revise_last(&Bar {
                close: bar.high,
                ..bar
            });
            live.revise_last(&bar);
        }
        for (l, w) in live.columns().iter().zip(&batch(make(), &b)) {
            same(l, w);
        }
    }
}
