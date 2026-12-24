//! Candlestick patterns: the 61 that TA-Lib recognises, under its names (`cdldoji`, …).
//!
//! What counts as a long body or a short shadow depends on the candles before it. The
//! measures, and each pattern's rules, follow TA-Lib's (BSD licence, see
//! THIRD_PARTY_NOTICES.md), and so do the values: 100 for a bullish pattern, -100 for a bearish one, 80 for a weaker
//! engulfing or harami, 200 for a confirmed hikkake, 0 for none.
//!
//! [`scan`] finds all of them in a stretch of bars; [`Pattern`] follows one bar by bar.

use crate::{Bar, Indicator};
use speedycharts_model::Bars;

/// Candles kept: the longest pattern (5) and the 10 before it that it is measured against.
const KEEP: usize = 15;
/// Bars before a stretch that [`scan`] needs to answer as if it had read everything: the
/// candles above, and a hikkake that still waits for its confirmation.
const LEAD: usize = KEEP + 3;

/// Something a candle's parts are compared with: the average of `part` over the `n` candles
/// before it (or the candle itself when 0), times `factor`.
struct Measure {
    part: Part,
    n: usize,
    factor: f64,
}

enum Part {
    Body,
    Range,
    /// Half of both shadows together.
    Shadow,
}

const fn measure(part: Part, n: usize, factor: f64) -> Measure {
    Measure { part, n, factor }
}

/// A long body is longer than this, a short one shorter.
static BODY: Measure = measure(Part::Body, 10, 1.0);
static DOJI: Measure = measure(Part::Range, 10, 0.1);
static SHADOW_LONG: Measure = measure(Part::Body, 0, 1.0);
static SHADOW_VERY_LONG: Measure = measure(Part::Body, 0, 2.0);
static SHADOW_SHORT: Measure = measure(Part::Shadow, 10, 1.0);
static SHADOW_VERY_SHORT: Measure = measure(Part::Range, 10, 0.1);
static NEAR: Measure = measure(Part::Range, 5, 0.2);
static FAR: Measure = measure(Part::Range, 5, 0.6);
static EQUAL: Measure = measure(Part::Range, 5, 0.05);

/// The last candles, `k` counting back from the newest (0).
#[derive(Clone)]
pub struct Candles {
    ring: [Bar; KEEP],
    seen: usize,
}

impl Candles {
    fn new() -> Self {
        Self {
            ring: [Bar::default(); KEEP],
            seen: 0,
        }
    }
    fn push(&mut self, b: &Bar) {
        self.ring[self.seen % KEEP] = *b;
        self.seen += 1;
    }
    fn at(&self, k: usize) -> &Bar {
        &self.ring[(self.seen - 1 - k) % KEEP]
    }
    fn o(&self, k: usize) -> f64 {
        self.at(k).open
    }
    fn h(&self, k: usize) -> f64 {
        self.at(k).high
    }
    fn l(&self, k: usize) -> f64 {
        self.at(k).low
    }
    fn c(&self, k: usize) -> f64 {
        self.at(k).close
    }
    fn top(&self, k: usize) -> f64 {
        self.o(k).max(self.c(k))
    }
    fn bottom(&self, k: usize) -> f64 {
        self.o(k).min(self.c(k))
    }
    fn body(&self, k: usize) -> f64 {
        (self.c(k) - self.o(k)).abs()
    }
    fn upper(&self, k: usize) -> f64 {
        self.h(k) - self.top(k)
    }
    fn lower(&self, k: usize) -> f64 {
        self.bottom(k) - self.l(k)
    }
    /// 1 for a rising (or flat) candle, -1 for a falling one.
    fn sign(&self, k: usize) -> i32 {
        if self.c(k) >= self.o(k) { 1 } else { -1 }
    }
    fn white(&self, k: usize) -> bool {
        self.sign(k) == 1
    }
    fn black(&self, k: usize) -> bool {
        !self.white(k)
    }
    fn size(&self, m: &Measure, k: usize) -> f64 {
        let part = |k: usize| match m.part {
            Part::Body => self.body(k),
            Part::Range => self.h(k) - self.l(k),
            Part::Shadow => (self.upper(k) + self.lower(k)) * 0.5,
        };
        m.factor
            * if m.n == 0 {
                part(k)
            } else {
                (1..=m.n).map(|j| part(k + j)).sum::<f64>() / m.n as f64
            }
    }
    fn long(&self, k: usize) -> bool {
        self.body(k) > self.size(&BODY, k)
    }
    fn short(&self, k: usize) -> bool {
        self.body(k) < self.size(&BODY, k)
    }
    fn small(&self, k: usize) -> bool {
        self.body(k) <= self.size(&BODY, k)
    }
    fn doji(&self, k: usize) -> bool {
        self.body(k) <= self.size(&DOJI, k)
    }
    fn no_upper(&self, k: usize) -> bool {
        self.upper(k) < self.size(&SHADOW_VERY_SHORT, k)
    }
    fn no_lower(&self, k: usize) -> bool {
        self.lower(k) < self.size(&SHADOW_VERY_SHORT, k)
    }
    /// `a` is within `m` (measured at candle `k`) of `b`.
    fn about(&self, a: f64, b: f64, m: &Measure, k: usize) -> bool {
        let d = self.size(m, k);
        a <= b + d && a >= b - d
    }
    /// The bodies of `a` and the earlier `b` leave a gap.
    fn gap_up(&self, a: usize, b: usize) -> bool {
        self.bottom(a) > self.top(b)
    }
    fn gap_down(&self, a: usize, b: usize) -> bool {
        self.top(a) < self.bottom(b)
    }
    /// So do the whole candles.
    fn clear_up(&self, a: usize, b: usize) -> bool {
        self.l(a) > self.h(b)
    }
    fn clear_down(&self, a: usize, b: usize) -> bool {
        self.h(a) < self.l(b)
    }
    /// The body of `a` lies inside that of `b`.
    fn inside(&self, a: usize, b: usize) -> bool {
        self.top(a) < self.top(b) && self.bottom(a) > self.bottom(b)
    }
}

type Rule = fn(&Candles) -> i32;

/// A pattern in the list.
pub struct Kind {
    /// TA-Lib's name, in lower case.
    pub id: &'static str,
    pub name: &'static str,
    /// How many candles it is made of.
    pub candles: usize,
    /// A shape that every few candles have (a long line, a spinning top).
    pub everyday: bool,
    /// Says that buyers and sellers are even, whatever its sign.
    pub neutral: bool,
    /// Others name the same thing more exactly.
    broad: bool,
    /// None for the hikkakes, which remember earlier bars.
    rule: Option<Rule>,
}

const fn kind(id: &'static str, name: &'static str, candles: usize, rule: Rule) -> Kind {
    Kind {
        id,
        name,
        candles,
        everyday: false,
        neutral: false,
        broad: false,
        rule: Some(rule),
    }
}

const fn everyday(id: &'static str, name: &'static str, rule: Rule) -> Kind {
    Kind {
        id,
        name,
        candles: 1,
        everyday: true,
        neutral: false,
        broad: false,
        rule: Some(rule),
    }
}

const fn neutral(k: Kind) -> Kind {
    Kind { neutral: true, ..k }
}

const fn broad(k: Kind) -> Kind {
    Kind { broad: true, ..k }
}

const fn waits(id: &'static str, name: &'static str, candles: usize) -> Kind {
    Kind {
        id,
        name,
        candles,
        everyday: false,
        neutral: false,
        broad: false,
        rule: None,
    }
}

fn when(yes: bool, value: i32) -> i32 {
    if yes { value } else { 0 }
}

/// Three rising candles, the second opening in or near the first one's body.
fn advancing(c: &Candles) -> bool {
    c.white(2)
        && c.white(1)
        && c.white(0)
        && c.c(0) > c.c(1)
        && c.c(1) > c.c(2)
        && c.o(1) > c.o(2)
        && c.o(1) <= c.c(2) + c.size(&NEAR, 2)
}

/// The third opens in or near the second one's body.
fn third_opens(c: &Candles) -> bool {
    c.o(0) > c.o(1) && c.o(0) <= c.c(1) + c.size(&NEAR, 1)
}

/// Evening star (`top`) or morning star, its middle candle already checked.
fn star(c: &Candles, top: bool, middle: bool) -> i32 {
    let base = middle && c.long(2) && c.long(0);
    if top {
        let falls = c.black(0) && c.c(0) < c.c(2) - c.body(2) * 0.3;
        when(base && c.white(2) && c.gap_up(1, 2) && falls, -100)
    } else {
        let rises = c.white(0) && c.c(0) > c.c(2) + c.body(2) * 0.3;
        when(base && c.black(2) && c.gap_down(1, 2) && rises, 100)
    }
}

/// A small body with one long shadow, below it (`lower`) or above.
fn one_shadow(c: &Candles, lower: bool) -> bool {
    let (long, none) = if lower {
        (c.lower(0), c.no_upper(0))
    } else {
        (c.upper(0), c.no_lower(0))
    };
    c.short(0) && long > c.size(&SHADOW_LONG, 0) && none
}

fn harami(c: &Candles, small: bool) -> i32 {
    if !c.long(1) || !small {
        0
    } else if c.inside(0, 1) {
        -100 * c.sign(1)
    } else {
        when(
            c.top(0) <= c.top(1) && c.bottom(0) >= c.bottom(1),
            -80 * c.sign(1),
        )
    }
}

/// A rising candle that opens below the low of a long falling one.
fn weak_bounce(c: &Candles) -> bool {
    c.black(1) && c.long(1) && c.white(0) && c.o(0) < c.l(1)
}

/// Two marubozu of opposite colours with a gap between them.
fn kick(c: &Candles) -> bool {
    let bare = |k: usize| c.long(k) && c.no_upper(k) && c.no_lower(k);
    c.sign(1) == -c.sign(0)
        && bare(1)
        && bare(0)
        && if c.black(1) {
            c.clear_up(0, 1)
        } else {
            c.clear_down(0, 1)
        }
}

/// Every pattern, in the order of its id.
#[rustfmt::skip]
pub static KINDS: &[Kind] = &[
    kind("cdl2crows", "Two Crows", 3, |c| when(
        c.white(2) && c.long(2) && c.black(1) && c.gap_up(1, 2) && c.black(0)
            && c.o(0) < c.o(1) && c.o(0) > c.c(1) && c.c(0) > c.o(2) && c.c(0) < c.c(2), -100)),
    kind("cdl3blackcrows", "Three Black Crows", 3, |c| when(
        c.white(3) && (0..3).all(|k| c.black(k) && c.no_lower(k))
            && c.o(1) < c.o(2) && c.o(1) > c.c(2) && c.o(0) < c.o(1) && c.o(0) > c.c(1)
            && c.h(3) > c.c(2) && c.c(2) > c.c(1) && c.c(1) > c.c(0), -100)),
    kind("cdl3inside", "Three Inside", 3, |c| when(
        c.long(2) && c.small(1) && c.inside(1, 2)
            && if c.white(2) { c.black(0) && c.c(0) < c.o(2) } else { c.white(0) && c.c(0) > c.o(2) },
        -100 * c.sign(2))),
    kind("cdl3linestrike", "Three-Line Strike", 4, |c| {
        let opens = |k: usize| c.o(k) >= c.bottom(k + 1) - c.size(&NEAR, k + 1)
            && c.o(k) <= c.top(k + 1) + c.size(&NEAR, k + 1);
        when(c.sign(3) == c.sign(2) && c.sign(2) == c.sign(1) && c.sign(0) == -c.sign(1)
            && opens(2) && opens(1)
            && if c.white(1) {
                c.c(1) > c.c(2) && c.c(2) > c.c(3) && c.o(0) > c.c(1) && c.c(0) < c.o(3)
            } else {
                c.c(1) < c.c(2) && c.c(2) < c.c(3) && c.o(0) < c.c(1) && c.c(0) > c.o(3)
            }, 100 * c.sign(1))
    }),
    kind("cdl3outside", "Three Outside", 3, |c| when(
        if c.white(1) {
            c.black(2) && c.c(1) > c.o(2) && c.o(1) < c.c(2) && c.c(0) > c.c(1)
        } else {
            c.white(2) && c.o(1) > c.c(2) && c.c(1) < c.o(2) && c.c(0) < c.c(1)
        }, 100 * c.sign(1))),
    kind("cdl3starsinsouth", "Three Stars in the South", 3, |c| when(
        c.black(2) && c.black(1) && c.black(0)
            && c.long(2) && c.lower(2) > c.size(&SHADOW_LONG, 2)
            && c.body(1) < c.body(2) && c.o(1) > c.c(2) && c.o(1) <= c.h(2)
            && c.l(1) < c.c(2) && c.l(1) >= c.l(2) && c.lower(1) > c.size(&SHADOW_VERY_SHORT, 1)
            && c.short(0) && c.no_lower(0) && c.no_upper(0)
            && c.l(0) > c.l(1) && c.h(0) < c.h(1), 100)),
    kind("cdl3whitesoldiers", "Three White Soldiers", 3, |c| when(
        advancing(c) && third_opens(c) && (0..3).all(|k| c.no_upper(k))
            && c.body(1) > c.body(2) - c.size(&FAR, 2) && c.body(0) > c.body(1) - c.size(&FAR, 1)
            && c.long(0), 100)),
    kind("cdlabandonedbaby", "Abandoned Baby", 3, |c| when(
        c.long(2) && c.doji(1) && c.long(0)
            && if c.white(2) {
                c.black(0) && c.c(0) < c.c(2) - c.body(2) * 0.3 && c.clear_up(1, 2) && c.clear_down(0, 1)
            } else {
                c.white(0) && c.c(0) > c.c(2) + c.body(2) * 0.3 && c.clear_down(1, 2) && c.clear_up(0, 1)
            }, 100 * c.sign(0))),
    kind("cdladvanceblock", "Advance Block", 3, |c| {
        let (b0, b1, b2) = (c.body(0), c.body(1), c.body(2));
        when(advancing(c) && third_opens(c) && c.long(2) && c.upper(2) < c.size(&SHADOW_SHORT, 2)
            && ((b1 < b2 - c.size(&FAR, 2) && b0 < b1 + c.size(&NEAR, 1))
                || b0 < b1 - c.size(&FAR, 1)
                || (b0 < b1 && b1 < b2
                    && (c.upper(0) > c.size(&SHADOW_SHORT, 0) || c.upper(1) > c.size(&SHADOW_SHORT, 1)))
                || (b0 < b1 && c.upper(0) > c.size(&SHADOW_LONG, 0))), -100)
    }),
    everyday("cdlbelthold", "Belt Hold", |c| when(
        c.long(0) && if c.white(0) { c.no_lower(0) } else { c.no_upper(0) }, 100 * c.sign(0))),
    kind("cdlbreakaway", "Breakaway", 5, |c| when(
        c.long(4) && c.sign(4) == c.sign(3) && c.sign(3) == c.sign(1) && c.sign(1) == -c.sign(0)
            && if c.black(4) {
                c.gap_down(3, 4) && c.h(2) < c.h(3) && c.l(2) < c.l(3) && c.h(1) < c.h(2) && c.l(1) < c.l(2)
                    && c.c(0) > c.o(3) && c.c(0) < c.c(4)
            } else {
                c.gap_up(3, 4) && c.h(2) > c.h(3) && c.l(2) > c.l(3) && c.h(1) > c.h(2) && c.l(1) > c.l(2)
                    && c.c(0) < c.o(3) && c.c(0) > c.c(4)
            }, 100 * c.sign(0))),
    everyday("cdlclosingmarubozu", "Closing Marubozu", |c| when(
        c.long(0) && if c.white(0) { c.no_upper(0) } else { c.no_lower(0) }, 100 * c.sign(0))),
    kind("cdlconcealbabyswall", "Concealing Baby Swallow", 4, |c| when(
        (0..4).all(|k| c.black(k)) && (2..4).all(|k| c.no_lower(k) && c.no_upper(k))
            && c.gap_down(1, 2) && c.upper(1) > c.size(&SHADOW_VERY_SHORT, 1) && c.h(1) > c.c(2)
            && c.h(0) > c.h(1) && c.l(0) < c.l(1), 100)),
    kind("cdlcounterattack", "Counterattack", 2, |c| when(
        c.sign(1) == -c.sign(0) && c.long(1) && c.long(0) && c.about(c.c(0), c.c(1), &EQUAL, 1),
        100 * c.sign(0))),
    kind("cdldarkcloudcover", "Dark Cloud Cover", 2, |c| when(
        c.white(1) && c.long(1) && c.black(0) && c.o(0) > c.h(1) && c.c(0) > c.o(1)
            && c.c(0) < c.c(1) - c.body(1) * 0.5, -100)),
    broad(neutral(kind("cdldoji", "Doji", 1, |c| when(c.doji(0), 100)))),
    kind("cdldojistar", "Doji Star", 2, |c| when(
        c.long(1) && c.doji(0) && if c.white(1) { c.gap_up(0, 1) } else { c.gap_down(0, 1) },
        -100 * c.sign(1))),
    kind("cdldragonflydoji", "Dragonfly Doji", 1, |c| when(
        c.doji(0) && c.no_upper(0) && c.lower(0) > c.size(&SHADOW_VERY_SHORT, 0), 100)),
    kind("cdlengulfing", "Engulfing", 2, |c| {
        let yes = if c.white(0) {
            c.black(1) && ((c.c(0) >= c.o(1) && c.o(0) < c.c(1)) || (c.c(0) > c.o(1) && c.o(0) <= c.c(1)))
        } else {
            c.white(1) && ((c.o(0) >= c.c(1) && c.c(0) < c.o(1)) || (c.o(0) > c.c(1) && c.c(0) <= c.o(1)))
        };
        let clear = c.o(0) != c.c(1) && c.c(0) != c.o(1);
        when(yes, if clear { 100 } else { 80 } * c.sign(0))
    }),
    kind("cdleveningdojistar", "Evening Doji Star", 3, |c| star(c, true, c.doji(1))),
    broad(kind("cdleveningstar", "Evening Star", 3, |c| star(c, true, c.small(1)))),
    kind("cdlgapsidesidewhite", "Side-by-Side White Lines", 3, |c| {
        let up = c.gap_up(1, 2) && c.gap_up(0, 2);
        when((up || (c.gap_down(1, 2) && c.gap_down(0, 2))) && c.white(1) && c.white(0)
            && c.about(c.body(0), c.body(1), &NEAR, 1) && c.about(c.o(0), c.o(1), &EQUAL, 1),
            if up { 100 } else { -100 })
    }),
    kind("cdlgravestonedoji", "Gravestone Doji", 1, |c| when(
        c.doji(0) && c.no_lower(0) && c.upper(0) > c.size(&SHADOW_VERY_SHORT, 0), 100)),
    kind("cdlhammer", "Hammer", 1, |c| when(
        one_shadow(c, true) && c.bottom(0) <= c.l(1) + c.size(&NEAR, 1), 100)),
    kind("cdlhangingman", "Hanging Man", 1, |c| when(
        one_shadow(c, true) && c.bottom(0) >= c.h(1) - c.size(&NEAR, 1), -100)),
    broad(kind("cdlharami", "Harami", 2, |c| harami(c, c.small(0)))),
    kind("cdlharamicross", "Harami Cross", 2, |c| harami(c, c.doji(0))),
    neutral(everyday("cdlhighwave", "High Wave", |c| when(
        c.short(0) && c.upper(0) > c.size(&SHADOW_VERY_LONG, 0) && c.lower(0) > c.size(&SHADOW_VERY_LONG, 0),
        100 * c.sign(0)))),
    waits("cdlhikkake", "Hikkake", 3),
    waits("cdlhikkakemod", "Modified Hikkake", 4),
    kind("cdlhomingpigeon", "Homing Pigeon", 2, |c| when(
        c.black(1) && c.black(0) && c.long(1) && c.small(0) && c.o(0) < c.o(1) && c.c(0) > c.c(1), 100)),
    kind("cdlidentical3crows", "Identical Three Crows", 3, |c| when(
        (0..3).all(|k| c.black(k) && c.no_lower(k)) && c.c(2) > c.c(1) && c.c(1) > c.c(0)
            && c.about(c.o(1), c.c(2), &EQUAL, 2) && c.about(c.o(0), c.c(1), &EQUAL, 1), -100)),
    kind("cdlinneck", "In-Neck", 2, |c| when(
        weak_bounce(c) && c.c(0) <= c.c(1) + c.size(&EQUAL, 1) && c.c(0) >= c.c(1), -100)),
    kind("cdlinvertedhammer", "Inverted Hammer", 1, |c| when(one_shadow(c, false) && c.gap_down(0, 1), 100)),
    kind("cdlkicking", "Kicking", 2, |c| when(kick(c), 100 * c.sign(0))),
    kind("cdlkickingbylength", "Kicking by Length", 2, |c| when(
        kick(c), 100 * c.sign(usize::from(c.body(0) <= c.body(1))))),
    kind("cdlladderbottom", "Ladder Bottom", 5, |c| when(
        (1..5).all(|k| c.black(k)) && c.o(4) > c.o(3) && c.o(3) > c.o(2)
            && c.c(4) > c.c(3) && c.c(3) > c.c(2) && c.upper(1) > c.size(&SHADOW_VERY_SHORT, 1)
            && c.white(0) && c.o(0) > c.o(1) && c.c(0) > c.h(1), 100)),
    broad(neutral(kind("cdllongleggeddoji", "Long-Legged Doji", 1, |c| when(
        c.doji(0) && (c.lower(0) > c.size(&SHADOW_LONG, 0) || c.upper(0) > c.size(&SHADOW_LONG, 0)), 100)))),
    everyday("cdllongline", "Long Line", |c| when(
        c.long(0) && c.upper(0) < c.size(&SHADOW_SHORT, 0) && c.lower(0) < c.size(&SHADOW_SHORT, 0),
        100 * c.sign(0))),
    kind("cdlmarubozu", "Marubozu", 1, |c| when(
        c.long(0) && c.no_upper(0) && c.no_lower(0), 100 * c.sign(0))),
    kind("cdlmatchinglow", "Matching Low", 2, |c| when(
        c.black(1) && c.black(0) && c.about(c.c(0), c.c(1), &EQUAL, 1), 100)),
    kind("cdlmathold", "Mat Hold", 5, |c| {
        let floor = c.c(4) - c.body(4) * 0.5;
        when(c.long(4) && (1..4).all(|k| c.short(k))
            && c.white(4) && c.black(3) && c.white(0) && c.gap_up(3, 4)
            && c.bottom(2) < c.c(4) && c.bottom(1) < c.c(4) && c.bottom(2) > floor && c.bottom(1) > floor
            && c.top(2) < c.o(3) && c.top(1) < c.top(2)
            && c.o(0) > c.c(1) && c.c(0) > c.h(3).max(c.h(2)).max(c.h(1)), 100)
    }),
    kind("cdlmorningdojistar", "Morning Doji Star", 3, |c| star(c, false, c.doji(1))),
    broad(kind("cdlmorningstar", "Morning Star", 3, |c| star(c, false, c.small(1)))),
    kind("cdlonneck", "On-Neck", 2, |c| when(
        weak_bounce(c) && c.about(c.c(0), c.l(1), &EQUAL, 1), -100)),
    kind("cdlpiercing", "Piercing Line", 2, |c| when(
        weak_bounce(c) && c.long(0) && c.c(0) < c.o(1) && c.c(0) > c.c(1) + c.body(1) * 0.5, 100)),
    neutral(kind("cdlrickshawman", "Rickshaw Man", 1, |c| {
        let (mid, near) = ((c.h(0) + c.l(0)) * 0.5, c.size(&NEAR, 0));
        when(c.doji(0) && c.lower(0) > c.size(&SHADOW_LONG, 0) && c.upper(0) > c.size(&SHADOW_LONG, 0)
            && c.bottom(0) <= mid + near && c.top(0) >= mid - near, 100)
    })),
    kind("cdlrisefall3methods", "Three Methods", 5, |c| {
        let s = f64::from(c.sign(4));
        when(c.long(4) && (1..4).all(|k| c.short(k) && c.sign(k) == -c.sign(4)) && c.long(0)
            && c.sign(0) == c.sign(4)
            && (1..4).all(|k| c.bottom(k) < c.h(4) && c.top(k) > c.l(4))
            && c.c(2) * s < c.c(3) * s && c.c(1) * s < c.c(2) * s
            && c.o(0) * s > c.c(1) * s && c.c(0) * s > c.c(4) * s, 100 * c.sign(4))
    }),
    kind("cdlseparatinglines", "Separating Lines", 2, |c| when(
        c.sign(1) == -c.sign(0) && c.about(c.o(0), c.o(1), &EQUAL, 1) && c.long(0)
            && if c.white(0) { c.no_lower(0) } else { c.no_upper(0) }, 100 * c.sign(0))),
    kind("cdlshootingstar", "Shooting Star", 1, |c| when(one_shadow(c, false) && c.gap_up(0, 1), -100)),
    everyday("cdlshortline", "Short Line", |c| when(
        c.short(0) && c.upper(0) < c.size(&SHADOW_SHORT, 0) && c.lower(0) < c.size(&SHADOW_SHORT, 0),
        100 * c.sign(0))),
    neutral(everyday("cdlspinningtop", "Spinning Top", |c| when(
        c.short(0) && c.upper(0) > c.body(0) && c.lower(0) > c.body(0), 100 * c.sign(0)))),
    kind("cdlstalledpattern", "Stalled Pattern", 3, |c| when(
        advancing(c) && c.long(2) && c.long(1) && c.no_upper(1) && c.short(0)
            && c.o(0) >= c.c(1) - c.body(0) - c.size(&NEAR, 1), -100)),
    kind("cdlsticksandwich", "Stick Sandwich", 3, |c| when(
        c.black(2) && c.white(1) && c.black(0) && c.l(1) > c.c(2) && c.about(c.c(0), c.c(2), &EQUAL, 2), 100)),
    kind("cdltakuri", "Takuri", 1, |c| when(
        c.doji(0) && c.no_upper(0) && c.lower(0) > c.size(&SHADOW_VERY_LONG, 0), 100)),
    kind("cdltasukigap", "Tasuki Gap", 3, |c| when(
        (c.body(1) - c.body(0)).abs() < c.size(&NEAR, 1)
            && if c.white(1) {
                c.gap_up(1, 2) && c.black(0) && c.o(0) < c.c(1) && c.o(0) > c.o(1)
                    && c.c(0) < c.o(1) && c.c(0) > c.top(2)
            } else {
                c.gap_down(1, 2) && c.white(0) && c.o(0) < c.o(1) && c.o(0) > c.c(1)
                    && c.c(0) > c.o(1) && c.c(0) < c.bottom(2)
            }, 100 * c.sign(1))),
    kind("cdlthrusting", "Thrusting", 2, |c| when(
        weak_bounce(c) && c.c(0) > c.c(1) + c.size(&EQUAL, 1) && c.c(0) <= c.c(1) + c.body(1) * 0.5, -100)),
    kind("cdltristar", "Tristar", 3, |c| {
        let d = c.size(&DOJI, 2);
        if !(0..3).all(|k| c.body(k) <= d) {
            0
        } else if c.gap_up(1, 2) && c.top(0) < c.top(1) {
            -100
        } else {
            when(c.gap_down(1, 2) && c.bottom(0) > c.bottom(1), 100)
        }
    }),
    kind("cdlunique3river", "Unique Three River", 3, |c| when(
        c.long(2) && c.black(2) && c.black(1) && c.c(1) > c.c(2) && c.o(1) <= c.o(2) && c.l(1) < c.l(2)
            && c.short(0) && c.white(0) && c.o(0) > c.l(1), 100)),
    kind("cdlupsidegap2crows", "Upside Gap Two Crows", 3, |c| when(
        c.white(2) && c.long(2) && c.black(1) && c.small(1) && c.gap_up(1, 2)
            && c.black(0) && c.o(0) > c.o(1) && c.c(0) < c.c(1) && c.c(0) > c.c(2), -100)),
    kind("cdlxsidegap3methods", "Gap Three Methods", 3, |c| when(
        c.sign(2) == c.sign(1) && c.sign(1) == -c.sign(0)
            && c.o(0) < c.top(1) && c.o(0) > c.bottom(1) && c.c(0) < c.top(2) && c.c(0) > c.bottom(2)
            && if c.white(2) { c.gap_up(1, 2) } else { c.gap_down(1, 2) }, 100 * c.sign(2))),
];

/// A false break of an inside bar, confirmed when price closes back beyond that bar within
/// three bars.
#[derive(Clone)]
struct Hikkake {
    modified: bool,
    /// Its answer, the level to close beyond, and the bars left to do it.
    waiting: Option<(i32, f64, u8)>,
}

impl Hikkake {
    fn next(&mut self, c: &Candles) -> i32 {
        let inner = |a: usize, b: usize| c.h(a) < c.h(b) && c.l(a) > c.l(b);
        let down = c.h(0) < c.h(1) && c.l(0) < c.l(1);
        let up = c.h(0) > c.h(1) && c.l(0) > c.l(1);
        let found = inner(1, 2)
            && if self.modified {
                inner(2, 3)
                    && ((down && c.c(2) <= c.l(2) + c.size(&NEAR, 2))
                        || (up && c.c(2) >= c.h(2) - c.size(&NEAR, 2)))
            } else {
                down || up
            };
        if found {
            let s = if down { 100 } else { -100 };
            let level = if down { c.h(1) } else { c.l(1) };
            self.waiting = Some((s, level, 3));
            return s;
        }
        let Some((s, level, left)) = self.waiting else {
            return 0;
        };
        if (s > 0 && c.c(0) > level) || (s < 0 && c.c(0) < level) {
            self.waiting = None;
            return s * 2;
        }
        self.waiting = (left > 1).then_some((s, level, left - 1));
        0
    }
}

/// One pattern followed bar by bar: its answer for each bar.
#[derive(Clone)]
pub struct Pattern {
    candles: Candles,
    rule: Option<Rule>,
    hikkake: Hikkake,
}

impl Pattern {
    pub fn new(id: &str) -> Option<Self> {
        let k = KINDS.iter().find(|k| k.id == id)?;
        Some(Self::of(k))
    }

    fn of(k: &Kind) -> Self {
        Self {
            candles: Candles::new(),
            rule: k.rule,
            hikkake: Hikkake {
                modified: k.candles == 4,
                waiting: None,
            },
        }
    }
}

impl Indicator for Pattern {
    fn outputs(&self) -> usize {
        1
    }
    fn warmup(&self) -> usize {
        KEEP - 1
    }
    fn update(&mut self, bar: &Bar, out: &mut [f64]) {
        self.candles.push(bar);
        out[0] = if self.candles.seen < KEEP {
            f64::NAN
        } else {
            f64::from(match self.rule {
                Some(f) => f(&self.candles),
                None => self.hikkake.next(&self.candles),
            })
        };
    }
    fn boxed_clone(&self) -> Box<dyn Indicator> {
        Box::new(self.clone())
    }
}

/// A pattern found in the bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Its last bar.
    pub index: usize,
    /// Its place in [`KINDS`].
    pub kind: usize,
    /// 100 or more for bullish, -100 or less for bearish (80 for a weak one).
    pub value: i32,
}

impl Hit {
    pub fn kind(&self) -> &'static Kind {
        &KINDS[self.kind]
    }
}

/// Every pattern that ends at a bar from `from` up to but not including `to`, in the order of
/// the bars; at each bar those made of the most candles come first, everyday shapes last.
pub fn scan(bars: &Bars, from: usize, to: usize) -> Vec<Hit> {
    let to = to.min(bars.len());
    let start = from.saturating_sub(LEAD);
    let mut candles = Candles::new();
    let mut hikkakes: Vec<(usize, Hikkake)> = KINDS
        .iter()
        .enumerate()
        .filter(|(_, k)| k.rule.is_none())
        .map(|(i, k)| (i, Pattern::of(k).hikkake))
        .collect();
    let mut hits = Vec::new();
    for index in start..to {
        candles.push(&Bar::of(bars, index));
        if candles.seen < KEEP {
            continue;
        }
        let first = hits.len();
        let mut add = |kind: usize, value: i32| {
            if value != 0 && index >= from {
                hits.push(Hit { index, kind, value });
            }
        };
        for (i, h) in &mut hikkakes {
            add(*i, h.next(&candles));
        }
        if index >= from {
            for (i, k) in KINDS.iter().enumerate() {
                if let Some(f) = k.rule {
                    add(i, f(&candles));
                }
            }
        }
        hits[first..].sort_by_key(|h: &Hit| {
            let k = h.kind();
            (
                k.everyday,
                std::cmp::Reverse(k.candles),
                k.broad,
                k.neutral,
                h.kind,
            )
        });
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch;
    use speedycharts_model::synthetic;

    /// The bars of `last`, after quiet candles (body 1, range 2).
    fn bars(last: &[[f64; 4]]) -> Bars {
        let mut b = Bars::default();
        let quiet = (0..20).map(|i| {
            if i % 2 == 0 {
                [100.0, 101.5, 99.5, 101.0]
            } else {
                [101.0, 101.5, 99.5, 100.0]
            }
        });
        for (i, [o, h, l, c]) in quiet.chain(last.iter().copied()).enumerate() {
            b.push(i as i64 * 86_400, o, h, l, c, 1.0);
        }
        b
    }

    /// The answer at the last bar.
    fn run(id: &str, last: &[[f64; 4]]) -> f64 {
        let col = batch(Box::new(Pattern::new(id).unwrap()), &bars(last));
        *col[0].last().unwrap()
    }

    #[test]
    fn textbook_examples() {
        let long_up = [100.0, 105.1, 99.9, 105.0];
        let long_down = [105.0, 105.1, 99.9, 100.0];
        assert_eq!(run("cdldoji", &[[100.0, 101.0, 99.0, 100.05]]), 100.0);
        assert_eq!(run("cdldoji", &[long_up]), 0.0);
        assert_eq!(run("cdlmarubozu", &[long_up]), 100.0);
        assert_eq!(run("cdlmarubozu", &[long_down]), -100.0);
        // Falls, then a rising body covers the falling one.
        let small_down = [100.5, 100.8, 99.8, 100.0];
        let covers = [99.9, 101.2, 99.7, 101.0];
        assert_eq!(run("cdlengulfing", &[small_down, covers]), 100.0);
        let touches = [100.0, 101.2, 99.7, 101.0];
        assert_eq!(run("cdlengulfing", &[small_down, touches]), 80.0);
        // A long shadow below a small body, at the previous low.
        assert_eq!(run("cdlhammer", &[[99.5, 99.8, 97.0, 99.7]]), 100.0);
        // Up, a small body above it, and down again.
        let small = [106.0, 106.6, 105.8, 106.3];
        let falls = [105.0, 105.2, 101.0, 101.5];
        assert_eq!(run("cdleveningstar", &[long_up, small, falls]), -100.0);
        let soldiers = [
            [100.0, 102.05, 99.9, 102.0],
            [101.0, 104.05, 100.9, 104.0],
            [103.0, 106.05, 102.9, 106.0],
        ];
        assert_eq!(run("cdl3whitesoldiers", &soldiers), 100.0);
        // The scan names the star before the plain shapes of its last candle.
        let hits = scan(&bars(&[long_up, small, falls]), 22, 23);
        assert_eq!(hits[0].kind().id, "cdleveningstar");
        assert_eq!((hits[0].index, hits[0].value), (22, -100));
    }

    #[test]
    fn hikkake_confirms_within_three_bars() {
        let setup = [
            [100.0, 110.0, 90.0, 105.0],
            [102.0, 106.0, 95.0, 100.0], // inside
            [98.0, 104.0, 93.0, 97.0],   // breaks down: 100
        ];
        assert_eq!(run("cdlhikkake", &setup), 100.0);
        let mut confirmed = setup.to_vec();
        confirmed.push([98.0, 107.0, 97.0, 106.5]);
        assert_eq!(run("cdlhikkake", &confirmed), 200.0);
    }

    #[test]
    fn a_scan_of_a_stretch_equals_every_pattern_followed_from_the_start() {
        let b = synthetic::daily(3000, 500.0, 11);
        let mut want = Vec::new();
        for (kind, k) in KINDS.iter().enumerate() {
            let col = &batch(Box::new(Pattern::of(k)), &b)[0];
            for (index, &v) in col.iter().enumerate() {
                if v.is_finite() && v != 0.0 {
                    want.push(Hit {
                        index,
                        kind,
                        value: v as i32,
                    });
                }
            }
        }
        let sorted = |mut h: Vec<Hit>| {
            h.sort_by_key(|h| (h.index, h.kind));
            h
        };
        let want = sorted(want);
        assert!(want.len() > 1000);
        assert_eq!(sorted(scan(&b, 0, b.len())), want);
        for from in [1, 17, 1234, 2990] {
            let part: Vec<Hit> = want.iter().copied().filter(|h| h.index >= from).collect();
            assert_eq!(sorted(scan(&b, from, b.len())), part, "from {from}");
        }
    }

    #[test]
    fn there_are_61() {
        assert_eq!(KINDS.len(), 61);
        for w in KINDS.windows(2) {
            assert!(w[0].id < w[1].id, "{} is out of order", w[1].id);
        }
    }
}
