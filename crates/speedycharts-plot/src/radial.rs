//! Charts around a centre.

use crate::axes::{Area, extent, head, named, nice};
use crate::scene::{Align, Color, Point, Scene, fit};
use crate::spec::{Kind, Res, Spec, fmt};
use std::f64::consts::{PI, TAU};

/// The point at an angle clockwise from the top.
pub fn polar(c: Point, r: f64, a: f64) -> Point {
    (c.0 + r * a.sin(), c.1 - r * a.cos())
}

/// A ring segment, flattened. A whole turn becomes a ring with a hole.
pub fn wedge(c: Point, r0: f64, r1: f64, a0: f64, a1: f64) -> Vec<Vec<Point>> {
    let n = (((a1 - a0).abs() / TAU) * 120.0).ceil().max(2.0) as usize;
    let arc = |r: f64| (0..=n).map(move |i| polar(c, r, a0 + (a1 - a0) * i as f64 / n as f64));
    if (a1 - a0).abs() >= TAU - 1e-9 {
        return if r0 > 0.0 {
            vec![arc(r1).collect(), arc(r0).collect()]
        } else {
            vec![arc(r1).collect()]
        };
    }
    let mut p: Vec<Point> = arc(r1).collect();
    if r0 > 0.0 {
        p.extend(arc(r0).collect::<Vec<_>>().into_iter().rev());
    } else {
        p.push(c);
    }
    vec![p]
}

/// Names and values above zero, for shares of a whole.
pub fn parts(s: &Spec) -> Res<Vec<(String, f64)>> {
    let mut m = s.matrix()?;
    if m.names.len() > 1 && m.cats.len() == 1 {
        // One row with a column per part.
        m.cats = std::mem::take(&mut m.names);
        m.values = vec![m.values.iter().map(|r| r[0]).collect()];
    }
    if m.values[0].iter().any(|v| *v < 0.0) {
        return Err("shares of a whole can't be negative".into());
    }
    let out: Vec<(String, f64)> = m
        .cats
        .into_iter()
        .zip(m.values.swap_remove(0))
        .filter(|p| p.1 > 0.0)
        .collect();
    if out.is_empty() {
        Err("there is nothing above zero to share out".into())
    } else {
        Ok(out)
    }
}

fn slices(s: &Spec, sc: &mut Scene, hole: f64, rose: bool) -> Res<()> {
    let p = parts(s)?;
    let names: Vec<String> = p.iter().map(|p| p.0.clone()).collect();
    let room = head(sc, s, &named(s, &names));
    let total: f64 = p.iter().map(|p| p.1).sum();
    let top = extent(p.iter().map(|p| p.1)).map_or(1.0, |e| e.1);
    let (c, r) = (room.mid(), room.radius() * 0.96);
    let bg = sc.theme.bg;
    let mut a = 0.0;
    for (i, (name, v)) in p.iter().enumerate() {
        let share = v / total;
        let turn = if rose {
            TAU / p.len() as f64
        } else {
            share * TAU
        };
        // Area, not radius, shows the value.
        let r1 = if rose { r * (v / top).sqrt() } else { r };
        let tip = format!("{name}: {} ({}%)", fmt(*v), fmt(share * 100.0));
        sc.shape(
            &wedge(c, r * hole, r1, a, a + turn),
            s.color(i),
            Some(bg),
            tip,
        );
        let mid = (r * hole + r1) / 2.0 + if hole == 0.0 { r1 * 0.12 } else { 0.0 };
        if mid * turn > 34.0 {
            sc.text(
                polar(c, mid, a + turn / 2.0),
                format!("{}%", fmt((share * 1000.0).round() / 10.0)),
                12.0,
                Align::Center,
                s.color(i).ink(),
            );
        }
        a += turn;
    }
    if hole > 0.0 {
        sc.label(c, fmt(total), 20.0, Align::Center, sc.theme.text, true);
    }
    Ok(())
}

pub fn pie(s: &Spec, sc: &mut Scene) -> Res<()> {
    slices(s, sc, 0.0, false)
}
pub fn donut(s: &Spec, sc: &mut Scene) -> Res<()> {
    slices(s, sc, s.num("hole", 0.6).clamp(0.05, 0.95), false)
}
pub fn rose(s: &Spec, sc: &mut Scene) -> Res<()> {
    slices(s, sc, 0.0, true)
}

/// Rings and spokes, with a scale up the first spoke.
fn web(sc: &mut Scene, c: Point, r: f64, top: f64, spokes: &[String], straight: bool) {
    let th = sc.theme.clone();
    let n = spokes.len();
    for i in 1..=4 {
        let q = r * i as f64 / 4.0;
        let k = if straight { n } else { 72 };
        let ring: Vec<Point> = (0..=k)
            .map(|j| polar(c, q, TAU * j as f64 / k as f64))
            .collect();
        sc.line(&ring, th.grid, 1.0);
        sc.text(
            (c.0 + 4.0, c.1 - q + 7.0),
            fmt(top * i as f64 / 4.0),
            10.0,
            Align::Left,
            th.muted,
        );
    }
    for (i, name) in spokes.iter().enumerate() {
        let a = TAU * i as f64 / n as f64;
        sc.line(&[c, polar(c, r, a)], th.grid, 1.0);
        let p = polar(c, r + 12.0, a);
        let align = if a.sin() > 0.1 {
            Align::Left
        } else if a.sin() < -0.1 {
            Align::Right
        } else {
            Align::Center
        };
        sc.text(p, fit(name, 11.0, 110.0), 11.0, align, th.muted);
    }
}

pub fn radar(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    if m.cats.len() < 3 {
        return Err("a radar chart needs at least three axes".into());
    }
    if m.values.iter().flatten().any(|v| *v < 0.0) {
        return Err("a radar chart needs values of zero or more".into());
    }
    let room = head(sc, s, &named(s, &m.names));
    let (c, r) = (room.mid(), room.radius() - 24.0);
    let top = s.num("max", nice(extent(m.values.concat()).map_or(1.0, |e| e.1)));
    web(sc, c, r, top, &m.cats, true);
    for (k, row) in m.values.iter().enumerate() {
        let at = |i: usize| {
            polar(
                c,
                r * (if row[i].is_finite() {
                    row[i] / top
                } else {
                    0.0
                })
                .min(1.0),
                TAU * i as f64 / row.len() as f64,
            )
        };
        let p: Vec<Point> = (0..row.len()).map(at).collect();
        sc.shape(
            std::slice::from_ref(&p),
            s.color(k).alpha(0.2),
            Some(s.color(k)),
            None,
        );
        for (i, p) in p.iter().enumerate() {
            sc.circle(
                *p,
                3.5,
                s.color(k),
                format!("{}\n{}: {}", m.names[k], m.cats[i], fmt(row[i])),
            );
        }
    }
    Ok(())
}

/// Bars out from the centre, stacked when there are several series: also a wind rose.
pub fn polar_bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    let v = |k: usize, c: usize| {
        if m.values[k][c] > 0.0 {
            m.values[k][c]
        } else {
            0.0
        }
    };
    let sum = |c: usize| (0..m.names.len()).map(|k| v(k, c)).sum::<f64>();
    let room = head(sc, s, &named(s, &m.names));
    let (c, r) = (room.mid(), room.radius() - 24.0);
    let top = nice(extent((0..m.cats.len()).map(sum)).map_or(1.0, |e| e.1));
    web(sc, c, r, top, &m.cats, false);
    let turn = TAU / m.cats.len() as f64;
    let bg = sc.theme.bg;
    for i in 0..m.cats.len() {
        let mut from = 0.0;
        for k in 0..m.names.len() {
            let to = from + v(k, i);
            if to > from {
                let a = turn * i as f64;
                let ring = wedge(
                    c,
                    r * from / top,
                    r * to / top,
                    a - turn * 0.42,
                    a + turn * 0.42,
                );
                sc.shape(
                    &ring,
                    s.color(k),
                    Some(bg),
                    format!("{}\n{}: {}", m.cats[i], m.names[k], fmt(v(k, i))),
                );
            }
            from = to;
        }
    }
    Ok(())
}

/// Bars bent into rings.
pub fn radial_bar(s: &Spec, sc: &mut Scene) -> Res<()> {
    let p = parts(s)?;
    let names: Vec<String> = p.iter().map(|p| p.0.clone()).collect();
    let room = head(sc, s, &named(s, &names));
    let top = s.num(
        "max",
        nice(extent(p.iter().map(|p| p.1)).map_or(1.0, |e| e.1)),
    );
    let (c, r) = (room.mid(), room.radius());
    let step = r * 0.75 / p.len() as f64;
    let grid = sc.theme.grid;
    for (i, (name, v)) in p.iter().enumerate() {
        let (r1, r0) = (r - step * i as f64, r - step * (i as f64 + 0.8));
        sc.shape(&wedge(c, r0, r1, 0.0, TAU * 0.75), grid, None, None);
        sc.shape(
            &wedge(c, r0, r1, 0.0, TAU * 0.75 * (v / top).min(1.0)),
            s.color(i),
            None,
            format!("{name}: {}", fmt(*v)),
        );
        sc.text(
            (c.0 - 6.0, c.1 - (r0 + r1) / 2.0),
            fit(name, 11.0, r * 0.9),
            11.0,
            Align::Right,
            sc.theme.muted,
        );
    }
    Ok(())
}

/// One number: the `value` option, or the last row of the value column.
fn single(s: &Spec) -> Res<f64> {
    if let Some(v) = s.opt("value") {
        return Ok(v);
    }
    let v = s.t.num(&s.value()?)?;
    v.iter()
        .rev()
        .find(|v| v.is_finite())
        .copied()
        .ok_or_else(|| "there is no value".into())
}

pub fn gauge(s: &Spec, sc: &mut Scene) -> Res<()> {
    let v = single(s)?;
    let (lo, hi) = (
        s.num("min", 0.0),
        s.num(
            "max",
            if (0.0..=100.0).contains(&v) {
                100.0
            } else {
                nice(v.abs())
            },
        ),
    );
    if hi <= lo {
        return Err("max must be above min".into());
    }
    let room = head(sc, s, &[]);
    let th = sc.theme.clone();
    let r = (room.w() / 2.0 - 30.0).min(room.h() * 0.62);
    let c = (room.mid().0, room.t + r + 12.0);
    let turn = |v: f64| (-0.7 + 1.4 * ((v - lo) / (hi - lo)).clamp(0.0, 1.0)) * PI;
    // Zones from falling to rising, unless a plain dial is asked for.
    for i in 0..60 {
        let t = (i as f64 + 0.5) / 60.0;
        let col = if s.flag("plain") {
            th.grid
        } else {
            th.diverging(t * 2.0 - 1.0)
                .mix(th.palette[1], 1.0 - (t * 2.0 - 1.0).abs())
        };
        let (a, b) = (
            lo + (hi - lo) * i as f64 / 60.0,
            lo + (hi - lo) * (i + 1) as f64 / 60.0,
        );
        sc.shape(&wedge(c, r * 0.8, r, turn(a), turn(b)), col, None, None);
    }
    for i in 0..=4 {
        let at = lo + (hi - lo) * i as f64 / 4.0;
        sc.text(
            polar(c, r * 0.7, turn(at)),
            fmt(at),
            11.0,
            Align::Center,
            th.muted,
        );
    }
    let a = turn(v);
    sc.poly(
        &[
            polar(c, r * 0.9, a),
            polar(c, 7.0, a + PI / 2.0),
            polar(c, 7.0, a - PI / 2.0),
        ],
        th.text,
        None,
    );
    sc.circle(c, 8.0, th.text, None);
    let unit = s.str("unit").unwrap_or("");
    sc.label(
        (c.0, c.1 + r * 0.42),
        format!("{}{unit}", fmt(v)),
        26.0,
        Align::Center,
        th.text,
        true,
    );
    if v < lo || v > hi {
        sc.note(format!(
            "{} is outside the dial's {} to {}.",
            fmt(v),
            fmt(lo),
            fmt(hi)
        ));
    }
    Ok(())
}

/// A share as the level in a round glass.
pub fn liquid(s: &Spec, sc: &mut Scene) -> Res<()> {
    let v = single(s)?;
    let part = v / s.num("max", if (0.0..=1.0).contains(&v) { 1.0 } else { 100.0 });
    let room = head(sc, s, &[]);
    let (c, r) = (room.mid(), room.radius() * 0.9);
    let col = s.color(0);
    sc.shape(&wedge(c, r - 3.0, r, 0.0, TAU), col, None, None);
    let q = r - 9.0;
    let level = c.1 + q * (1.0 - 2.0 * part.clamp(0.0, 1.0));
    let mut p = Vec::new();
    for i in 0..=80 {
        let x = -q + 2.0 * q * i as f64 / 80.0;
        let edge = (q * q - x * x).max(0.0).sqrt();
        let wave = if (0.02..0.98).contains(&part) {
            (x / q * PI * 1.5).sin() * q * 0.04
        } else {
            0.0
        };
        p.push((c.0 + x, (level + wave).clamp(c.1 - edge, c.1 + edge)));
    }
    p.extend((0..=60).map(|i| polar(c, q, PI / 2.0 + PI * i as f64 / 60.0)));
    sc.poly(&p, col.alpha(0.75), format!("{}%", fmt(part * 100.0)));
    sc.label(
        c,
        format!("{}%", fmt((part * 1000.0).round() / 10.0)),
        30.0,
        Align::Center,
        sc.theme.text,
        true,
    );
    Ok(())
}

/// Points by angle (degrees, clockwise from the top) and distance.
pub fn polar_scatter(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (x, y) = (
        s.field("x", &["angle", "theta"], Some(Kind::Number))?,
        s.field("y", &["radius", "r"], Some(Kind::Number))?,
    );
    let (a, r) = (s.t.num(&x)?, s.t.num(&y)?);
    let room = head(sc, s, &[]);
    let (c, big) = (room.mid(), room.radius() - 24.0);
    let top = nice(extent(r.iter().map(|r| r.abs())).map_or(1.0, |e| e.1));
    let spokes: Vec<String> = (0..12).map(|i| format!("{}°", i * 30)).collect();
    web(sc, c, big, top, &spokes, false);
    let ok: Vec<(f64, f64)> = a
        .into_iter()
        .zip(r)
        .filter(|p| p.0.is_finite() && p.1 >= 0.0)
        .collect();
    let at = |p: &(f64, f64)| polar(c, big * p.1 / top, p.0.to_radians());
    if s.flag("line") {
        sc.line(&ok.iter().map(at).collect::<Vec<_>>(), s.color(0), 1.5);
    }
    for p in &ok {
        sc.circle(
            at(p),
            4.0,
            s.color(0).alpha(0.8),
            format!("{}°: {}", fmt(p.0), fmt(p.1)),
        );
    }
    Ok(())
}

/// Three shares of a whole, one per corner.
pub fn ternary(s: &Spec, sc: &mut Scene) -> Res<()> {
    let label = s.str("label");
    let cols: Vec<String> = if s.list("y").len() == 3 {
        s.list("y")
    } else {
        s.t.names
            .iter()
            .filter(|n| Some(n.as_str()) != label && s.t.kind(n) == Kind::Number)
            .take(3)
            .cloned()
            .collect()
    };
    if cols.len() != 3 {
        return Err("a ternary chart needs three columns of numbers".into());
    }
    let v: Vec<Vec<f64>> = cols.iter().map(|c| s.t.num(c)).collect::<Res<_>>()?;
    let names = label.map(|l| s.t.text(l)).transpose()?;
    let room: Area = head(sc, s, &[]).inset(18.0);
    let side = room.w().min(room.h() / 0.866);
    let (m, th) = (room.mid(), sc.theme.clone());
    let (top, y1) = (m.1 - side * 0.433, m.1 + side * 0.433);
    let corner = [(m.0, top), (m.0 - side / 2.0, y1), (m.0 + side / 2.0, y1)];
    let at = |w: [f64; 3]| {
        (0..3).fold((0.0, 0.0), |p, i| {
            (p.0 + corner[i].0 * w[i], p.1 + corner[i].1 * w[i])
        })
    };
    for i in 0..=5 {
        let t = i as f64 / 5.0;
        for (a, b) in [
            ([t, 1.0 - t, 0.0], [t, 0.0, 1.0 - t]),
            ([1.0 - t, t, 0.0], [0.0, t, 1.0 - t]),
            ([1.0 - t, 0.0, t], [0.0, 1.0 - t, t]),
        ] {
            sc.line(&[at(a), at(b)], th.grid, 1.0);
        }
    }
    sc.text(
        (m.0, top - 12.0),
        cols[0].clone(),
        12.0,
        Align::Center,
        th.text,
    );
    sc.text(
        (corner[1].0, y1 + 12.0),
        cols[1].clone(),
        12.0,
        Align::Center,
        th.text,
    );
    sc.text(
        (corner[2].0, y1 + 12.0),
        cols[2].clone(),
        12.0,
        Align::Center,
        th.text,
    );
    for i in 0..s.t.rows {
        let w = [v[0][i], v[1][i], v[2][i]];
        let sum: f64 = w.iter().sum();
        if sum > 0.0 && w.iter().all(|w| *w >= 0.0) {
            let w = w.map(|w| w / sum);
            let name = names
                .as_ref()
                .map_or(String::new(), |n| format!("{}\n", n[i]));
            let tip = format!(
                "{name}{} {}%, {} {}%, {} {}%",
                cols[0],
                fmt(w[0] * 100.0),
                cols[1],
                fmt(w[1] * 100.0),
                cols[2],
                fmt(w[2] * 100.0)
            );
            let c: Color = s.color(0).alpha(0.85);
            sc.circle(at(w), 5.0, c, tip);
        }
    }
    Ok(())
}
