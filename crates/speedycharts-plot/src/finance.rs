//! Charts made from price bars: rows of time, open, high, low, close and volume, with
//! a `symbol` column when there are several.

use crate::axes::{Area, Axis, Dom, Frame, extent, frame, head, nice};
use crate::business;
use crate::scene::{Align, Point, Scene, fit};
use crate::spec::{Kind, Res, Spec, Table, civil, date_text, fmt, month_name, unique};
use crate::stats::{self, correlation, deviation, mean, quantile};
use serde_json::{Map, Value, json};

const YEAR: f64 = 365.25 * 86_400.0;

#[derive(Clone, Debug, Default)]
pub struct Bars {
    pub name: String,
    pub t: Vec<f64>,
    pub o: Vec<f64>,
    pub h: Vec<f64>,
    pub l: Vec<f64>,
    pub c: Vec<f64>,
    pub v: Vec<f64>,
}

/// Every symbol's bars, in time order, without rows that have no price.
fn bars(s: &Spec) -> Res<Vec<Bars>> {
    let col = |n: &str| {
        s.t.names
            .iter()
            .find(|x| x.eq_ignore_ascii_case(n))
            .cloned()
    };
    let t = s.t.num(
        &col("time")
            .or(col("date"))
            .ok_or("price charts need a \"time\" column")?,
    )?;
    let c = s.t.num(
        &col("close")
            .or(col("price"))
            .ok_or("price charts need a \"close\" column")?,
    )?;
    let part = |n: &str| col(n).map_or_else(|| Ok(c.clone()), |n| s.t.num(&n));
    let (o, h, l) = (part("open")?, part("high")?, part("low")?);
    let v = col("volume").map_or_else(|| Ok(vec![0.0; t.len()]), |n| s.t.num(&n))?;
    let who = match s.str("series").map(String::from).or(col("symbol")) {
        Some(n) => s.t.text(&n)?,
        None => vec!["Price".to_string(); t.len()],
    };
    let mut out = Vec::new();
    for name in unique(&who) {
        let mut rows: Vec<usize> = (0..t.len())
            .filter(|i| {
                who[*i] == name
                    && [t[*i], o[*i], h[*i], l[*i], c[*i]]
                        .iter()
                        .all(|x| x.is_finite())
            })
            .collect();
        rows.sort_by(|a, b| t[*a].total_cmp(&t[*b]));
        rows.dedup_by(|a, b| t[*a] == t[*b]);
        let take = |x: &[f64]| rows.iter().map(|i| x[*i]).collect::<Vec<f64>>();
        if rows.len() > 1 {
            let v = take(&v)
                .into_iter()
                .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
                .collect();
            out.push(Bars {
                name,
                t: take(&t),
                o: take(&o),
                h: take(&h),
                l: take(&l),
                c: take(&c),
                v,
            });
        }
    }
    if out.is_empty() {
        Err("price charts need at least two bars".into())
    } else {
        Ok(out)
    }
}

fn one(s: &Spec, sc: &mut Scene) -> Res<Bars> {
    let mut b = bars(s)?;
    if b.len() > 1 {
        sc.note(format!(
            "Shows {} only; this chart draws one symbol.",
            b[0].name
        ));
    }
    Ok(b.swap_remove(0))
}

/// Closes at the times every symbol has.
struct Closes {
    names: Vec<String>,
    t: Vec<f64>,
    c: Vec<Vec<f64>>,
}

fn closes(s: &Spec, least: usize) -> Res<Closes> {
    let b = bars(s)?;
    if b.len() < least {
        return Err(format!(
            "this chart needs at least {least} symbols: give rows a \"symbol\" column"
        ));
    }
    let key = |t: f64| t.to_bits();
    let maps: Vec<std::collections::HashMap<u64, f64>> = b
        .iter()
        .map(|b| {
            b.t.iter()
                .map(|t| key(*t))
                .zip(b.c.iter().copied())
                .collect()
        })
        .collect();
    let t: Vec<f64> = b[0]
        .t
        .iter()
        .copied()
        .filter(|t| {
            maps.iter()
                .all(|m| m.get(&key(*t)).is_some_and(|c| *c > 0.0))
        })
        .collect();
    if t.len() < 3 {
        return Err(
            "the symbols have fewer than three times in common with prices above zero".into(),
        );
    }
    let c = maps
        .iter()
        .map(|m| t.iter().map(|t| m[&key(*t)]).collect())
        .collect();
    Ok(Closes {
        names: b.into_iter().map(|b| b.name).collect(),
        t,
        c,
    })
}

fn returns(c: &[f64]) -> Vec<f64> {
    c.windows(2).map(|w| w[1] / w[0] - 1.0).collect()
}

/// How many steps of this length make a year, measured rather than assumed.
fn per_year(t: &[f64]) -> f64 {
    ((t.len() - 1) as f64 / ((t[t.len() - 1] - t[0]) / YEAR).max(1e-9)).max(1.0)
}

/// Hand derived rows to another chart, keeping the titles and look.
fn hand(s: &Spec, data: Value, more: Value) -> Res<Spec> {
    let keep = [
        "title",
        "subtitle",
        "colors",
        "xTitle",
        "yTitle",
        "log",
        "bins",
        "zero",
        "horizontal",
        "smooth",
        "trend",
    ];
    let mut o: Map<String, Value> =
        s.o.iter()
            .filter(|(k, _)| keep.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
    for (k, v) in more.as_object().into_iter().flatten() {
        o.entry(k.clone()).or_insert(v.clone());
    }
    Ok(Spec {
        t: Table::parse(&data)?,
        o,
        theme: s.theme.clone(),
    })
}

/// Lines over time by name.
fn over_time(
    s: &Spec,
    sc: &mut Scene,
    t: &[f64],
    lines: Vec<(String, Vec<f64>)>,
    y: &str,
    draw: fn(&Spec, &mut Scene) -> Res<()>,
) -> Res<()> {
    let mut data = Map::new();
    data.insert("time".into(), json!(t));
    let names: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
    lines
        .into_iter()
        .for_each(|(n, v)| drop(data.insert(n, json!(v))));
    draw(
        &hand(
            s,
            Value::Object(data),
            json!({ "x": "time", "y": names, "yTitle": y }),
        )?,
        sc,
    )
}

/// Bars side by side without the gaps of nights and weekends.
fn row_frame(s: &Spec, sc: &mut Scene, room: Area, t: &[f64], y: Dom) -> Frame {
    frame(
        sc,
        s,
        room,
        Dom::Band(t.iter().map(|t| date_text(*t)).collect()),
        y,
    )
}

fn ohlc_tip(b: &Bars, i: usize) -> String {
    let v = if b.v[i] > 0.0 {
        format!("\nvolume {}", fmt(b.v[i]))
    } else {
        String::new()
    };
    format!(
        "{} {}\nopen {}, high {}\nlow {}, close {}{v}",
        b.name,
        date_text(b.t[i]),
        fmt(b.o[i]),
        fmt(b.h[i]),
        fmt(b.l[i]),
        fmt(b.c[i])
    )
}

#[derive(PartialEq)]
enum Look {
    Candle,
    Hollow,
    Ohlc,
    HighLow,
    Column,
}

fn candles(s: &Spec, sc: &mut Scene, b: &Bars, look: Look) {
    let room = head(sc, s, &[]);
    let f = row_frame(
        s,
        sc,
        room,
        &b.t,
        Dom::around(b.l.iter().chain(&b.h).copied(), look == Look::Column),
    );
    let th = sc.theme.clone();
    let w = (f.x.band() * 0.36).max(0.5);
    for i in 0..b.t.len() {
        let x = f.x.at(i as f64);
        let [o, h, l, c] = [b.o[i], b.h[i], b.l[i], b.c[i]].map(|v| f.y.at(v));
        let up = if look == Look::Candle || look == Look::Hollow {
            b.c[i] >= b.o[i]
        } else {
            i == 0 || b.c[i] >= b.c[i - 1]
        };
        let color = if up { th.up } else { th.down };
        let tip = ohlc_tip(b, i);
        match look {
            Look::Candle | Look::Hollow => {
                sc.line(&[(x, h), (x, o.min(c))], color, 1.0);
                sc.line(&[(x, l), (x, o.max(c))], color, 1.0);
                let (a, z) = (o.min(c), o.max(c).max(o.min(c) + 1.0));
                let fill = if look == Look::Hollow && up {
                    th.bg
                } else {
                    color
                };
                sc.shape(
                    &[vec![(x - w, a), (x + w, a), (x + w, z), (x - w, z)]],
                    fill,
                    Some(color),
                    tip,
                );
            }
            Look::Ohlc => {
                sc.line_tip(&[(x, h), (x, l)], color, 1.5, tip);
                sc.line(&[(x - w, o), (x, o)], color, 1.5);
                sc.line(&[(x, c), (x + w, c)], color, 1.5);
            }
            Look::HighLow => sc.rect((x - w, h), (x + w, l.max(h + 1.0)), s.color(0), tip),
            Look::Column => sc.rect((x - w, c), (x + w, f.y.at(0.0)), color, tip),
        }
    }
}

pub fn candlestick(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    candles(
        s,
        sc,
        &b,
        if s.flag("hollow") {
            Look::Hollow
        } else {
            Look::Candle
        },
    );
    Ok(())
}
pub fn ohlc(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    candles(s, sc, &b, Look::Ohlc);
    Ok(())
}
pub fn high_low(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    candles(s, sc, &b, Look::HighLow);
    Ok(())
}
pub fn columns(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    candles(s, sc, &b, Look::Column);
    Ok(())
}

pub fn heikin(b: &Bars) -> Bars {
    let mut out = b.clone();
    for i in 0..b.t.len() {
        out.c[i] = (b.o[i] + b.h[i] + b.l[i] + b.c[i]) / 4.0;
        out.o[i] = if i == 0 {
            (b.o[0] + b.c[0]) / 2.0
        } else {
            (out.o[i - 1] + out.c[i - 1]) / 2.0
        };
        out.h[i] = b.h[i].max(out.o[i]).max(out.c[i]);
        out.l[i] = b.l[i].min(out.o[i]).min(out.c[i]);
    }
    out
}

pub fn heikin_ashi(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    candles(s, sc, &heikin(&b), Look::Candle);
    sc.note("Heikin-Ashi bars are averages, not traded prices.");
    Ok(())
}

/// Candles as wide as their share of the volume.
pub fn equivolume(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let total: f64 = b.v.iter().sum();
    if total <= 0.0 {
        return Err("equivolume needs a \"volume\" column".into());
    }
    let room = head(sc, s, &[]);
    let f = frame(
        sc,
        s,
        room,
        Dom::Num(0.0, total),
        Dom::around(b.l.iter().chain(&b.h).copied(), false),
    );
    let th = sc.theme.clone();
    let mut at = 0.0;
    for i in 0..b.t.len() {
        let next = at + b.v[i];
        let color = if i == 0 || b.c[i] >= b.c[i - 1] {
            th.up
        } else {
            th.down
        };
        let ((x0, y0), (x1, y1)) = (f.at(at, b.h[i]), f.at(next, b.l[i]));
        let y1 = y1.max(y0 + 1.0);
        sc.shape(
            &[vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]],
            color.alpha(0.65),
            Some(color),
            ohlc_tip(&b, i),
        );
        at = next;
    }
    sc.note("The bottom axis is volume so far.");
    Ok(())
}

/// The box or reversal size asked for, else one that suits the price's usual move.
fn size(s: &Spec, b: &Bars, name: &str) -> Res<f64> {
    if let Some(v) = s.opt(name) {
        return if v > 0.0 {
            Ok(v)
        } else {
            Err(format!("\"{name}\" must be above zero"))
        };
    }
    let mut r: Vec<f64> = (1..b.t.len())
        .map(|i| (b.h[i].max(b.c[i - 1]) - b.l[i].min(b.c[i - 1])).abs())
        .collect();
    r.sort_by(f64::total_cmp);
    Ok(nice(quantile(&r, 0.5).max(mean(&b.c).abs() * 1e-4)))
}

fn sized(sc: &mut Scene, what: &str, v: f64) {
    sc.note(format!("{what}: {}.", fmt(v)));
}

/// Bricks as (time, from, to).
pub fn bricks(b: &Bars, size: f64) -> Vec<(f64, f64, f64)> {
    let base = (b.c[0] / size).floor();
    // The last brick's low and high, in bricks.
    let (mut lo, mut hi) = (base, base);
    let mut out = Vec::new();
    for (t, c) in b.t.iter().zip(&b.c) {
        let at = c / size;
        while at >= hi + 1.0 && out.len() < 100_000 {
            (lo, hi) = (hi, hi + 1.0);
            out.push((*t, lo * size, hi * size));
        }
        while at <= lo - 1.0 && out.len() < 100_000 {
            (lo, hi) = (lo - 1.0, lo);
            out.push((*t, hi * size, lo * size));
        }
    }
    out
}

/// Bars without wicks, from → to, one after the other.
fn blocks(s: &Spec, sc: &mut Scene, p: &[(f64, f64, f64)]) -> Res<()> {
    if p.is_empty() {
        return Err("the price never moved a whole step; use a smaller size".into());
    }
    let skip = p.len().saturating_sub(4000);
    if skip > 0 {
        sc.note(format!("Shows the last 4,000 of {}.", p.len()));
    }
    let p = &p[skip..];
    let room = head(sc, s, &[]);
    let t: Vec<f64> = p.iter().map(|p| p.0).collect();
    let f = row_frame(
        s,
        sc,
        room,
        &t,
        Dom::around(p.iter().flat_map(|p| [p.1, p.2]), false),
    );
    let (th, w) = (sc.theme.clone(), f.x.band() * 0.47);
    for (i, (t, a, b)) in p.iter().enumerate() {
        let x = f.x.at(i as f64);
        sc.rect(
            (x - w, f.y.at(*a)),
            (x + w, f.y.at(*b)),
            if b >= a { th.up } else { th.down },
            format!("{}\n{} to {}", date_text(*t), fmt(*a), fmt(*b)),
        );
    }
    Ok(())
}

pub fn renko(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let k = size(s, &b, "box")?;
    sized(sc, "Brick size", k);
    blocks(s, sc, &bricks(&b, k))
}

/// A new line only past the last one, or past the last `n` to turn round.
pub fn breaks(b: &Bars, n: usize) -> Vec<(f64, f64, f64)> {
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    let mut first = b.c[0];
    for (t, c) in b.t.iter().zip(&b.c).skip(1) {
        let Some(last) = out.last().copied() else {
            if *c != first {
                out.push((*t, first, *c));
                first = *c;
            }
            continue;
        };
        let recent = &out[out.len().saturating_sub(n)..];
        let hi = recent.iter().map(|l| l.1.max(l.2)).fold(f64::MIN, f64::max);
        let lo = recent.iter().map(|l| l.1.min(l.2)).fold(f64::MAX, f64::min);
        let up = last.2 > last.1;
        if up && *c > last.2 || !up && *c < last.2 {
            out.push((*t, last.2, *c));
        } else if up && *c < lo || !up && *c > hi {
            out.push((*t, last.1, *c));
        }
    }
    out
}

pub fn line_break(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    blocks(
        s,
        sc,
        &breaks(&b, s.num("lines", 3.0).clamp(1.0, 20.0) as usize),
    )
}

/// Bars that each cover the same distance, following open, the nearer end, the other, close.
pub fn ranges(b: &Bars, size: f64) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    let mut open = b.o[0];
    let (mut lo, mut hi) = (open, open);
    for i in 0..b.t.len() {
        let path = if b.c[i] >= b.o[i] {
            [b.o[i], b.l[i], b.h[i], b.c[i]]
        } else {
            [b.o[i], b.h[i], b.l[i], b.c[i]]
        };
        for p in path {
            loop {
                if out.len() >= 100_000 {
                    return out;
                }
                if p > lo + size {
                    let end = lo + size;
                    out.push((b.t[i], open, end));
                    (open, lo, hi) = (end, end, end);
                } else if p < hi - size {
                    let end = hi - size;
                    out.push((b.t[i], open, end));
                    (open, lo, hi) = (end, end, end);
                } else {
                    (lo, hi) = (lo.min(p), hi.max(p));
                    break;
                }
            }
        }
    }
    out
}

pub fn range_bars(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let k = size(s, &b, "range")?;
    sized(sc, "Range", k);
    sc.note("The path inside each source bar is assumed: finer bars are more exact.");
    blocks(s, sc, &ranges(&b, k))
}

/// Turning points as (time, price): the line goes on until it reverses by `turn`.
pub fn kagi_turns(b: &Bars, turn: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
    let mut p = vec![(b.t[0], b.c[0])];
    let mut dir = 0;
    for (t, c) in b.t.iter().zip(&b.c).skip(1) {
        let last = p[p.len() - 1].1;
        let far = (c - last).abs() >= turn(last);
        let way = if *c > last { 1 } else { -1 };
        if dir == 0 {
            if far {
                dir = way;
                p.push((*t, *c));
            }
        } else if way == dir && *c != last {
            let i = p.len() - 1;
            p[i] = (*t, *c);
        } else if way != dir && far {
            dir = way;
            p.push((*t, *c));
        }
    }
    p
}

pub fn kagi(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let p = if let Some(pct) = s.opt("percent").filter(|p| *p > 0.0) {
        sc.note(format!("Reversal: {}%.", fmt(pct)));
        kagi_turns(&b, |c| c.abs() * pct / 100.0)
    } else {
        let k = size(s, &b, "reversal")?
            * if s.o.contains_key("reversal") {
                1.0
            } else {
                2.0
            };
        sized(sc, "Reversal", k);
        kagi_turns(&b, |_| k)
    };
    if p.len() < 2 {
        return Err("the price never moved far enough to turn; use a smaller reversal".into());
    }
    let room = head(sc, s, &[]);
    let t: Vec<f64> = p.iter().map(|p| p.0).collect();
    let f = row_frame(s, sc, room, &t, Dom::around(p.iter().map(|p| p.1), false));
    let th = sc.theme.clone();
    // Thick (rising) above the last high, thin (falling) below the last low.
    let mut thick = p[1].1 > p[0].1;
    let look = |thick| if thick { (th.up, 3.5) } else { (th.down, 1.5) };
    for i in 1..p.len() {
        let x = f.x.at(i as f64);
        let (a, z) = (p[i - 1].1, p[i].1);
        let (c, w) = look(thick);
        sc.line(&[(f.x.at(i as f64 - 1.0), f.y.at(a)), (x, f.y.at(a))], c, w);
        let edge = if i > 1 { p[i - 2].1 } else { a };
        let flips = i > 1 && (z > a && !thick && z > edge || z < a && thick && z < edge);
        let tip = format!("{}\n{} to {}", date_text(p[i].0), fmt(a), fmt(z));
        if flips {
            sc.line_tip(&[(x, f.y.at(a)), (x, f.y.at(edge))], c, w, tip.clone());
            thick = !thick;
            let (c, w) = look(thick);
            sc.line_tip(&[(x, f.y.at(edge)), (x, f.y.at(z))], c, w, tip);
        } else {
            sc.line_tip(&[(x, f.y.at(a)), (x, f.y.at(z))], c, w, tip);
        }
    }
    Ok(())
}

/// Columns of boxes: rising or not, lowest and highest box, and when it began.
pub fn figure(b: &Bars, size: f64, back: i64) -> Vec<(bool, i64, i64, f64)> {
    let mut out: Vec<(bool, i64, i64, f64)> = Vec::new();
    let start = (b.c[0] / size).floor() as i64;
    for (t, c) in b.t.iter().zip(&b.c).skip(1) {
        // A box counts once the price has gone all the way through it.
        let (up, down) = (
            (c / size + 1e-9).floor() as i64,
            (c / size - 1e-9).ceil() as i64,
        );
        match out.last_mut() {
            None => {
                if up > start {
                    out.push((true, start, up, *t));
                } else if down < start {
                    out.push((false, down, start, *t));
                }
            }
            Some(l) if l.0 => {
                if up > l.2 {
                    l.2 = up;
                } else if down <= l.2 - back {
                    let top = l.2 - 1;
                    out.push((false, down, top, *t));
                }
            }
            Some(l) => {
                if down < l.1 {
                    l.1 = down;
                } else if up >= l.1 + back {
                    let low = l.1 + 1;
                    out.push((true, low, up, *t));
                }
            }
        }
    }
    out
}

pub fn point_figure(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let k = size(s, &b, "box")?;
    let back = s.num("reversal", 3.0).clamp(1.0, 20.0) as i64;
    let p = figure(&b, k, back);
    if p.is_empty() {
        return Err("the price never moved a whole box; use a smaller box".into());
    }
    let count: i64 = p.iter().map(|c| c.2 - c.1 + 1).sum();
    if count > 40_000 {
        return Err("too many boxes to draw; use a larger box".into());
    }
    sc.note(format!(
        "Box: {}, reversal: {back} boxes, from closes.",
        fmt(k)
    ));
    let room = head(sc, s, &[]);
    let t: Vec<f64> = p.iter().map(|p| p.3).collect();
    let (lo, hi) = (
        p.iter().map(|p| p.1).min().unwrap_or(0),
        p.iter().map(|p| p.2).max().unwrap_or(1),
    );
    let f = row_frame(
        s,
        sc,
        room,
        &t,
        Dom::Num((lo as f64 - 0.5) * k, (hi as f64 + 0.5) * k),
    );
    let th = sc.theme.clone();
    let r = (f.x.band() * 0.4).min((f.y.at(0.0) - f.y.at(k)).abs() * 0.42);
    for (i, (up, a, z, t)) in p.iter().enumerate() {
        let tip = format!(
            "{} from {}\n{} to {}",
            if *up { "Rising" } else { "Falling" },
            date_text(*t),
            fmt(*a as f64 * k),
            fmt(*z as f64 * k)
        );
        for n in *a..=*z {
            let (x, y) = f.at(i as f64, n as f64 * k);
            if *up {
                sc.line_tip(&[(x - r, y - r), (x + r, y + r)], th.up, 1.5, tip.clone());
                sc.line(&[(x - r, y + r), (x + r, y - r)], th.up, 1.5);
            } else {
                let ring = |r: f64| {
                    (0..=16)
                        .map(move |i| std::f64::consts::TAU * i as f64 / 16.0)
                        .map(move |a| (x + r * a.cos(), y + r * a.sin()))
                        .collect::<Vec<Point>>()
                };
                sc.line_tip(&ring(r), th.down, 1.5, tip.clone());
            }
        }
    }
    Ok(())
}

/// Several symbols from the same start, in percent.
pub fn comparison(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 1)?;
    let lines = c
        .names
        .into_iter()
        .zip(c.c)
        .map(|(n, v)| (n, v.iter().map(|x| (x / v[0] - 1.0) * 100.0).collect()))
        .collect();
    over_time(s, sc, &c.t, lines, "Change, %", business::line)
}

pub fn ratio(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 2)?;
    let line = c.c[0].iter().zip(&c.c[1]).map(|(a, b)| a / b).collect();
    let name = format!("{} / {}", c.names[0], c.names[1]);
    over_time(
        s,
        sc,
        &c.t,
        vec![(name.clone(), line)],
        &name,
        business::line,
    )
}

/// One price less a multiple of another, with its mean and two deviations.
pub fn spread(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 2)?;
    let (a, b) = (&c.c[0], &c.c[1]);
    // The hedge that fits best over the whole period, unless one is given.
    let fit = correlation(a, b) * deviation(a) / deviation(b);
    let k = s
        .opt("hedge")
        .unwrap_or(if fit.is_finite() { fit } else { 1.0 });
    let line: Vec<f64> = a.iter().zip(b).map(|(a, b)| a - k * b).collect();
    let (m, d) = (mean(&line), deviation(&line));
    let flat = |v: f64| vec![v; line.len()];
    let lines = vec![
        ("Spread".into(), line.clone()),
        ("Mean".into(), flat(m)),
        ("+2 deviations".into(), flat(m + 2.0 * d)),
        ("-2 deviations".into(), flat(m - 2.0 * d)),
    ];
    sc.note("The mean, deviations and any fitted hedge use the whole period, so they include what came later.");
    over_time(
        s,
        sc,
        &c.t,
        lines,
        &format!(
            "{} {} {} × {}",
            c.names[0],
            if k < 0.0 { "+" } else { "-" },
            fmt(k.abs()),
            c.names[1]
        ),
        business::line,
    )
}

fn window(s: &Spec, n: usize) -> usize {
    (s.num("window", 60.0) as usize)
        .clamp(3, (n / 2).max(3))
        .min(n)
}

fn rolling(s: &Spec, sc: &mut Scene, y: &str, f: impl Fn(&[f64], &[f64]) -> f64) -> Res<()> {
    let c = closes(s, 2)?;
    let r: Vec<Vec<f64>> = c.c.iter().map(|c| returns(c)).collect();
    let w = window(s, r[0].len());
    let last = c.names.len() - 1;
    let lines = (0..last)
        .map(|k| {
            (
                format!("{} with {}", c.names[k], c.names[last]),
                (w..=r[k].len())
                    .map(|i| f(&r[k][i - w..i], &r[last][i - w..i]))
                    .collect(),
            )
        })
        .collect();
    over_time(
        s,
        sc,
        &c.t[w..],
        lines,
        &format!("{y}, {w} bars"),
        business::line,
    )
}

pub fn rolling_correlation(s: &Spec, sc: &mut Scene) -> Res<()> {
    rolling(s, sc, "Correlation", correlation)
}
pub fn rolling_beta(s: &Spec, sc: &mut Scene) -> Res<()> {
    rolling(s, sc, "Beta", |a, b| {
        correlation(a, b) * deviation(a) / deviation(b)
    })
}

pub fn volatility(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 1)?;
    let (n, k) = (c.t.len() - 1, per_year(&c.t).sqrt() * 100.0);
    let w = window(s, n);
    let lines = c
        .names
        .into_iter()
        .zip(&c.c)
        .map(|(name, c)| {
            (
                name,
                returns(c).windows(w).map(|r| deviation(r) * k).collect(),
            )
        })
        .collect();
    over_time(
        s,
        sc,
        &c.t[w..],
        lines,
        &format!("Volatility a year, %, {w} bars"),
        business::line,
    )
}

pub fn drawdown(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 1)?;
    let lines = c.names.into_iter().zip(c.c).map(|(n, v)| {
        let mut top = 0f64;
        let d = v.iter().map(|x| {
            top = top.max(*x);
            (x / top - 1.0) * 100.0
        });
        (n, d.collect())
    });
    over_time(
        s,
        sc,
        &c.t,
        lines.collect(),
        "Below the high so far, %",
        business::area,
    )
}

pub fn returns_histogram(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 1)?;
    let data: Map<String, Value> = c
        .names
        .iter()
        .zip(&c.c)
        .map(|(n, c)| {
            (
                n.clone(),
                json!(returns(c).iter().map(|r| r * 100.0).collect::<Vec<_>>()),
            )
        })
        .collect();
    stats::histogram(
        &hand(
            s,
            Value::Object(data),
            json!({ "y": c.names, "xTitle": "Return per bar, %" }),
        )?,
        sc,
    )
}

/// Each month's return, by year.
pub fn seasonality(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    let mut last: Vec<((i32, u32), f64)> = Vec::new();
    for (t, c) in b.t.iter().zip(&b.c) {
        let (y, m, _) = civil(*t);
        match last.last_mut() {
            Some(l) if l.0 == (y, m) => l.1 = *c,
            _ => last.push(((y, m), *c)),
        }
    }
    // The first month counts from the first price, which may be part way through it.
    let mut from = b.c[0];
    let years: Vec<i32> = (last[0].0.0..=last[last.len() - 1].0.0).collect();
    let mut v = vec![vec![f64::NAN; 12]; years.len() + 1];
    for ((y, m), c) in &last {
        v[(y - years[0]) as usize][*m as usize - 1] = (c / from - 1.0) * 100.0;
        from = *c;
    }
    for m in 0..12 {
        let all: Vec<f64> = v[..years.len()]
            .iter()
            .map(|r| r[m])
            .filter(|v| v.is_finite())
            .collect();
        if !all.is_empty() {
            v[years.len()][m] = mean(&all);
        }
    }
    let rows: Vec<String> = years
        .iter()
        .map(i32::to_string)
        .chain(["Average".to_string()])
        .collect();
    let months: Vec<String> = (1..=12).map(|m| month_name(m).to_string()).collect();
    stats::cells(s, sc, &months, &rows, &v, None, "%");
    Ok(())
}

pub fn symbol_correlation(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 2)?;
    let r: Vec<Vec<f64>> = c.c.iter().map(|c| returns(c)).collect();
    let m: Vec<Vec<f64>> = r
        .iter()
        .map(|a| r.iter().map(|b| correlation(a, b)).collect())
        .collect();
    stats::cells(s, sc, &c.names, &c.names, &m, Some((-1.0, 1.0)), "");
    sc.note(format!(
        "Of returns over the {} bars all symbols have.",
        c.t.len()
    ));
    Ok(())
}

/// Yearly return and volatility of each symbol, in percent.
fn risk_return(c: &Closes) -> Vec<(f64, f64)> {
    let k = per_year(&c.t);
    c.c.iter()
        .map(|c| {
            let r = returns(c);
            (deviation(&r) * k.sqrt() * 100.0, mean(&r) * k * 100.0)
        })
        .collect()
}

pub fn risk_scatter(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 1)?;
    let p = risk_return(&c);
    let data = json!({ "symbol": c.names, "risk": p.iter().map(|p| p.0).collect::<Vec<_>>(), "return": p.iter().map(|p| p.1).collect::<Vec<_>>() });
    let more = json!({ "x": "risk", "y": "return", "label": "symbol", "xTitle": "Volatility a year, %", "yTitle": "Average return a year, %" });
    stats::scatter(&hand(s, data, more)?, sc)?;
    sc.note("From past prices; not a forecast.");
    Ok(())
}

/// The same numbers every time from the same seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Random long-only mixes of the symbols, by risk and return.
pub fn frontier(s: &Spec, sc: &mut Scene) -> Res<()> {
    let c = closes(s, 2)?;
    if c.names.len() > 30 {
        return Err("an efficient frontier takes at most 30 symbols".into());
    }
    let k = per_year(&c.t);
    let r: Vec<Vec<f64>> = c.c.iter().map(|c| returns(c)).collect();
    let (m, n) = (r.iter().map(|r| mean(r) * k).collect::<Vec<_>>(), r.len());
    let cov: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| {
                    if i == j {
                        deviation(&r[i]).powi(2) * k
                    } else {
                        let x = correlation(&r[i], &r[j]) * deviation(&r[i]) * deviation(&r[j]) * k;
                        if x.is_finite() { x } else { 0.0 }
                    }
                })
                .collect()
        })
        .collect();
    let free = s.num("riskFree", 0.0) / 100.0;
    let mut dice = Dice(s.num("seed", 7.0) as u64);
    let mix = |w: &[f64]| {
        let ret: f64 = w.iter().zip(&m).map(|(w, m)| w * m).sum();
        let var: f64 = (0..n)
            .map(|i| (0..n).map(|j| w[i] * w[j] * cov[i][j]).sum::<f64>())
            .sum();
        (var.max(0.0).sqrt(), ret)
    };
    let mixes: Vec<(Vec<f64>, (f64, f64))> = (0..3000)
        .map(|i| {
            // Every third mix leans hard on a few symbols, to reach the edges.
            let p = if i % 3 == 0 { 4.0 } else { 1.0 };
            let raw: Vec<f64> = (0..n)
                .map(|_| (-(1.0 - dice.next()).ln()).powf(p))
                .collect();
            let sum: f64 = raw.iter().sum::<f64>().max(1e-300);
            let w: Vec<f64> = raw.iter().map(|x| x / sum).collect();
            let at = mix(&w);
            (w, at)
        })
        .collect();
    let own = risk_return(&c);
    let sharpe = |p: (f64, f64)| {
        if p.0 > 0.0 {
            (p.1 - free) / p.0
        } else {
            f64::NAN
        }
    };
    let (lo, hi) = extent(mixes.iter().map(|m| sharpe(m.1))).unwrap_or((0.0, 1.0));
    let room = head(sc, s, &[]);
    let th = sc.theme.clone();
    let x = Dom::around(
        mixes
            .iter()
            .map(|m| m.1.0 * 100.0)
            .chain(own.iter().map(|p| p.0)),
        false,
    );
    let y = Dom::around(
        mixes
            .iter()
            .map(|m| m.1.1 * 100.0)
            .chain(own.iter().map(|p| p.1)),
        false,
    );
    let mut o = s.o.clone();
    o.entry("xTitle").or_insert(json!("Volatility a year, %"));
    o.entry("yTitle")
        .or_insert(json!("Average return a year, %"));
    let s2 = Spec {
        t: s.t.clone(),
        o,
        theme: s.theme.clone(),
    };
    let f = frame(sc, &s2, room, x, y);
    let tell = |w: &[f64], p: (f64, f64)| {
        let mut parts: Vec<(f64, &String)> = w
            .iter()
            .copied()
            .zip(&c.names)
            .filter(|p| p.0 >= 0.005)
            .collect();
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        let list: Vec<String> = parts
            .iter()
            .take(6)
            .map(|(w, n)| format!("{n} {}%", fmt((w * 100.0).round())))
            .collect();
        format!(
            "volatility {}%, return {}%\n{}",
            fmt(p.0 * 100.0),
            fmt(p.1 * 100.0),
            list.join(", ")
        )
    };
    for (w, p) in &mixes {
        let t = (sharpe(*p) - lo) / (hi - lo).max(1e-12);
        sc.circle(
            f.at(p.0 * 100.0, p.1 * 100.0),
            2.0,
            th.palette[0].mix(th.palette[1], t).alpha(0.55),
            tell(w, *p),
        );
    }
    for (what, best) in [
        (
            "Least risk",
            mixes.iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)),
        ),
        (
            "Best return for risk",
            mixes
                .iter()
                .max_by(|a, b| sharpe(a.1).total_cmp(&sharpe(b.1))),
        ),
    ] {
        if let Some((w, p)) = best {
            let q = f.at(p.0 * 100.0, p.1 * 100.0);
            sc.circle(q, 7.0, th.text, format!("{what}\n{}", tell(w, *p)));
            sc.text((q.0, q.1 - 15.0), what, 11.0, Align::Center, th.text);
        }
    }
    for (name, p) in c.names.iter().zip(own) {
        let q = f.at(p.0, p.1);
        sc.circle(
            q,
            5.0,
            th.up,
            format!("{name}\nvolatility {}%, return {}%", fmt(p.0), fmt(p.1)),
        );
        sc.text(
            (q.0, q.1 + 13.0),
            fit(name, 11.0, 120.0),
            11.0,
            Align::Center,
            th.muted,
        );
    }
    sc.note("3,000 random long-only mixes of past returns. It describes the past; it is not advice or a forecast.");
    Ok(())
}

/// Where the price could go if past returns came again in random order.
pub fn monte_carlo(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = one(s, sc)?;
    if b.c.iter().any(|c| *c <= 0.0) {
        return Err("a simulation needs prices above zero".into());
    }
    let r = returns(&b.c);
    let steps = s.num("steps", 60.0).clamp(2.0, 500.0) as usize;
    let paths = s.num("paths", 1000.0).clamp(100.0, 5000.0) as usize;
    let mut dice = Dice(s.num("seed", 7.0) as u64);
    let last = b.c[b.c.len() - 1];
    let mut at = vec![last; paths];
    let levels = [0.05, 0.25, 0.5, 0.75, 0.95];
    let mut band = vec![[last; 5]];
    for _ in 0..steps {
        at.iter_mut().for_each(|p| {
            *p *= 1.0 + r[((dice.next() * r.len() as f64) as usize).min(r.len() - 1)]
        });
        let mut sorted = at.clone();
        sorted.sort_by(f64::total_cmp);
        band.push(levels.map(|q| quantile(&sorted, q)));
    }
    let past = b.c.len().min(steps * 2);
    let c = &b.c[b.c.len() - past..];
    let room = head(sc, s, &[]);
    let y = Dom::around(
        c.iter().copied().chain(band.iter().flatten().copied()),
        false,
    );
    let f = frame(sc, s, room, Dom::Num(1.0 - past as f64, steps as f64), y);
    let col = s.color(0);
    let edge = |k: usize| {
        band.iter()
            .enumerate()
            .map(move |(i, b)| (i as f64, b[k]))
            .map(|p| f.at(p.0, p.1))
            .collect::<Vec<Point>>()
    };
    for (lo, hi, a, what) in [
        (0, 4, 0.18, "9 in 10 paths"),
        (1, 3, 0.3, "half of the paths"),
    ] {
        let mut p = edge(hi);
        p.extend(edge(lo).into_iter().rev());
        let end = band[steps];
        sc.poly(
            &p,
            col.alpha(a),
            format!("{what} end from {} to {}", fmt(end[lo]), fmt(end[hi])),
        );
    }
    let line: Vec<Point> = c
        .iter()
        .enumerate()
        .map(|(i, c)| f.at(i as f64 + 1.0 - past as f64, *c))
        .collect();
    sc.line(&line, sc.theme.text, 1.5);
    sc.line_tip(
        &edge(2),
        col,
        2.0,
        format!("Middle path ends at {}", fmt(band[steps][2])),
    );
    sc.note(format!("{paths} paths of past returns drawn at random, {steps} bars ahead. A picture of past variation, not a forecast."));
    Ok(())
}

/// Colours for how far each symbol has moved, sized by traded value.
pub fn market_map(s: &Spec, sc: &mut Scene) -> Res<()> {
    let b = bars(s)?;
    let n = s.num("bars", 1.0).max(1.0) as usize;
    let rows: Vec<Value> = b
        .iter()
        .map(|b| {
            let k = b.c.len() - 1;
            let from = b.c[k.saturating_sub(n)];
            let value = b.c[k] * b.v[k];
            json!({ "symbol": b.name, "traded": if value > 0.0 { value } else { 1.0 }, "change": (b.c[k] / from - 1.0) * 100.0 })
        })
        .collect();
    let s = hand(
        s,
        json!(rows),
        json!({ "levels": ["symbol"], "value": "traded", "tint": "change" }),
    )?;
    crate::tree::treemap(&s, sc)?;
    sc.note(format!(
        "Size: value traded in the last bar. Colour and number: % change over {n} bar{}.",
        if n == 1 { "" } else { "s" }
    ));
    Ok(())
}

/// A row of price, change and a small line for each symbol.
pub fn sparklines(s: &Spec, sc: &mut Scene) -> Res<()> {
    let rows: Vec<(String, Vec<f64>)> = match bars(s) {
        Ok(b) => b.into_iter().map(|b| (b.name, b.c)).collect(),
        // Any columns of numbers will do.
        Err(_) => {
            s.t.names
                .iter()
                .filter(|n| s.t.kind(n) == Kind::Number)
                .map(|n| {
                    Ok((
                        n.clone(),
                        s.t.num(n)?.into_iter().filter(|v| v.is_finite()).collect(),
                    ))
                })
                .collect::<Res<_>>()?
        }
    };
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|r| r.1.len() > 1)
        .take(40)
        .collect();
    if rows.is_empty() {
        return Err("there are no numbers to draw".into());
    }
    let room = head(sc, s, &[]);
    let (h, th) = ((room.h() / rows.len() as f64).min(64.0), sc.theme.clone());
    for (i, (name, v)) in rows.iter().enumerate() {
        let y = room.t + h * (i as f64 + 0.5);
        let (a, z) = (v[0], v[v.len() - 1]);
        let color = if z >= a { th.up } else { th.down };
        let w = room.w();
        sc.text(
            (room.l, y),
            fit(name, 12.0, w * 0.2),
            12.0,
            Align::Left,
            th.text,
        );
        sc.text((room.l + w * 0.35, y), fmt(z), 12.0, Align::Right, th.text);
        if a != 0.0 {
            let d = (z / a - 1.0) * 100.0;
            sc.text(
                (room.l + w * 0.47, y),
                format!(
                    "{}{}%",
                    if d >= 0.0 { "+" } else { "" },
                    fmt((d * 100.0).round() / 100.0)
                ),
                12.0,
                Align::Right,
                color,
            );
        }
        let (lo, hi) = extent(v.iter().copied()).unwrap_or((0.0, 1.0));
        let x = Axis {
            dom: Dom::Num(0.0, (v.len() - 1) as f64),
            a: room.l + w * 0.5,
            b: room.r - 6.0,
        };
        let up = Axis {
            dom: Dom::Num(lo, if hi > lo { hi } else { lo + 1.0 }),
            a: y + h * 0.36,
            b: y - h * 0.36,
        };
        let step = (v.len() / 400).max(1);
        let p: Vec<Point> = v
            .iter()
            .enumerate()
            .filter(|(i, _)| i % step == 0 || *i == v.len() - 1)
            .map(|(i, v)| (x.at(i as f64), up.at(*v)))
            .collect();
        sc.line_tip(
            &p,
            color,
            1.5,
            format!("{name}\nlow {}, high {}", fmt(lo), fmt(hi)),
        );
        sc.circle(p[p.len() - 1], 3.0, color, None);
    }
    Ok(())
}
