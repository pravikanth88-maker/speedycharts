//! Links between things, stages, and words.

use crate::axes::{extent, head, named};
use crate::radial::{parts, polar, wedge};
use crate::scene::{Align, Point, Scene, fit, text_width};
use crate::spec::{Kind, Res, Spec, fmt, unique};
use crate::tree::curve;
use std::f64::consts::TAU;

struct Links {
    names: Vec<String>,
    /// From, to and how much.
    links: Vec<(usize, usize, f64)>,
}

fn links(s: &Spec) -> Res<Links> {
    let a = s.field("source", &["from"], Some(Kind::Text))?;
    let b = match s.field("target", &["to"], Some(Kind::Text))? {
        // Neither column is named: the second text column.
        b if b == a => {
            s.t.names
                .iter()
                .find(|n| **n != a && s.t.kind(n) == Kind::Text)
                .cloned()
                .ok_or("say which column is \"target\"")?
        }
        b => b,
    };
    let (from, to) = (s.t.text(&a)?, s.t.text(&b)?);
    let v = match s.value() {
        Ok(v) if v != a && v != b => s.t.num(&v)?,
        _ => vec![1.0; from.len()],
    };
    let names = unique(
        &from
            .iter()
            .zip(&to)
            .flat_map(|(a, b)| [a.clone(), b.clone()])
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>(),
    );
    let at = |n: &String| names.iter().position(|x| x == n);
    let mut links: Vec<(usize, usize, f64)> = Vec::new();
    for i in 0..from.len() {
        if let (Some(a), Some(b), true) = (at(&from[i]), at(&to[i]), v[i] > 0.0) {
            match links.iter_mut().find(|l| l.0 == a && l.1 == b) {
                Some(l) => l.2 += v[i],
                None => links.push((a, b, v[i])),
            }
        }
    }
    if links.is_empty() {
        return Err("there are no links with a value above zero".into());
    }
    Ok(Links { names, links })
}

pub fn sankey(s: &Spec, sc: &mut Scene) -> Res<()> {
    let l = links(s)?;
    let n = l.names.len();
    if n > 300 {
        return Err("a Sankey diagram takes at most 300 names".into());
    }
    // A column further right than everything that flows in.
    let mut col = vec![0usize; n];
    for round in 0..=n {
        let mut moved = false;
        for (a, b, _) in &l.links {
            if col[*b] < col[*a] + 1 {
                col[*b] = col[*a] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
        if round == n {
            return Err("the links go round in a circle, which a Sankey diagram can't show; try a chord diagram".into());
        }
    }
    let last = *col.iter().max().unwrap_or(&1);
    let sum = |i: usize, out: bool| {
        l.links
            .iter()
            .filter(|x| (if out { x.0 } else { x.1 }) == i)
            .map(|x| x.2)
            .sum::<f64>()
    };
    let size: Vec<f64> = (0..n).map(|i| sum(i, true).max(sum(i, false))).collect();
    // What only receives goes to the end.
    (0..n)
        .filter(|i| sum(*i, true) == 0.0)
        .for_each(|i| col[i] = last);
    let mut columns: Vec<Vec<usize>> = (0..=last)
        .map(|c| (0..n).filter(|i| col[*i] == c).collect())
        .collect();
    let room = head(sc, s, &[]);
    let most = columns.iter().map(Vec::len).max().unwrap_or(1) as f64;
    let gap = (room.h() * 0.35 / most).min(14.0);
    let k = columns
        .iter()
        .filter(|c| !c.is_empty())
        .map(|c| (room.h() - gap * (c.len() - 1) as f64) / c.iter().map(|i| size[*i]).sum::<f64>())
        .fold(f64::INFINITY, f64::min);
    let mut y = vec![0.0; n];
    let place = |columns: &[Vec<usize>], y: &mut Vec<f64>| {
        for c in columns {
            let tall = c.iter().map(|i| size[*i] * k).sum::<f64>()
                + gap * c.len().saturating_sub(1) as f64;
            let mut at = room.t + (room.h() - tall) / 2.0;
            for i in c {
                y[*i] = at;
                at += size[*i] * k + gap;
            }
        }
    };
    place(&columns, &mut y);
    // Order each column by where its links go, back and forth, to cross less.
    for round in 0..12 {
        for c in &mut columns {
            let pull = |i: usize| {
                let (mut w, mut sum) = (0.0, 0.0);
                for (a, b, v) in &l.links {
                    let other = if round % 2 == 0 && *b == i {
                        *a
                    } else if round % 2 == 1 && *a == i {
                        *b
                    } else {
                        continue;
                    };
                    w += v;
                    sum += v * (y[other] + size[other] * k / 2.0);
                }
                if w > 0.0 {
                    sum / w
                } else {
                    y[i] + size[i] * k / 2.0
                }
            };
            let mut keyed: Vec<(f64, usize)> = c.iter().map(|i| (pull(*i), *i)).collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            *c = keyed.into_iter().map(|p| p.1).collect();
        }
        place(&columns, &mut y);
    }
    let bar = 14.0;
    let x = |c: usize| room.l + (room.w() - bar) * c as f64 / last.max(1) as f64;
    let (mut out, mut into) = (y.clone(), y.clone());
    let mut order: Vec<&(usize, usize, f64)> = l.links.iter().collect();
    order.sort_by(|a, b| (y[a.0] + y[a.1]).total_cmp(&(y[b.0] + y[b.1])));
    for (a, b, v) in order {
        let h = v * k;
        let (p, q) = ((x(col[*a]) + bar, out[*a]), (x(col[*b]), into[*b]));
        out[*a] += h;
        into[*b] += h;
        let m = (p.0 + q.0) / 2.0;
        let side = |d: f64| {
            (0..=20)
                .map(move |i| {
                    curve(
                        (p.0, p.1 + d),
                        (m, p.1 + d),
                        (m, q.1 + d),
                        (q.0, q.1 + d),
                        i as f64 / 20.0,
                    )
                })
                .collect::<Vec<Point>>()
        };
        let mut ring = side(0.0);
        ring.extend(side(h).into_iter().rev());
        sc.poly(
            &ring,
            s.color(*a).alpha(0.4),
            format!("{} → {}: {}", l.names[*a], l.names[*b], fmt(*v)),
        );
    }
    let ink = sc.theme.text;
    for i in 0..n {
        let (x, h) = (x(col[i]), size[i] * k);
        sc.rect(
            (x, y[i]),
            (x + bar, y[i] + h.max(1.0)),
            s.color(i),
            format!("{}: {}", l.names[i], fmt(size[i])),
        );
        let wide = room.w() / last.max(1) as f64 - bar - 14.0;
        let (px, align) = if col[i] == last {
            (x - 6.0, Align::Right)
        } else {
            (x + bar + 6.0, Align::Left)
        };
        sc.text(
            (px, y[i] + h / 2.0),
            fit(&l.names[i], 12.0, wide),
            12.0,
            align,
            ink,
        );
    }
    Ok(())
}

pub fn chord(s: &Spec, sc: &mut Scene) -> Res<()> {
    let l = links(s)?;
    let n = l.names.len();
    let size: Vec<f64> = (0..n).map(|i| l.links.iter().map(|x| if x.0 == i { x.2 } else { 0.0 } + if x.1 == i && x.0 != i { x.2 } else { 0.0 }).sum()).collect();
    let total: f64 = size.iter().sum();
    let pad = (0.03f64).min(TAU * 0.25 / n as f64);
    let k = (TAU - pad * n as f64) / total;
    let room = head(sc, s, &named(s, &l.names));
    let (c, r) = (room.mid(), room.radius() - 18.0);
    let mut at = Vec::new();
    let mut a = 0.0;
    for v in &size {
        at.push(a);
        a += v * k + pad;
    }
    let start = at.clone();
    let mut order: Vec<&(usize, usize, f64)> = l.links.iter().collect();
    order.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (i, j, v) in order {
        let mut take = |i: usize| {
            let a = at[i];
            at[i] += v * k;
            (a, at[i])
        };
        let p = take(*i);
        let q = if i == j { p } else { take(*j) };
        let arc = |(a, b): (f64, f64)| {
            (0..=12).map(move |t| polar(c, r * 0.94, a + (b - a) * t as f64 / 12.0))
        };
        let over = |a: Point, b: Point| (1..16).map(move |t| curve(a, c, c, b, t as f64 / 16.0));
        let mut ring: Vec<Point> = arc(p).collect();
        ring.extend(over(ring[12], polar(c, r * 0.94, q.0)));
        ring.extend(arc(q));
        let end = ring[ring.len() - 1];
        ring.extend(over(end, ring[0]));
        sc.poly(
            &ring,
            s.color(*i).alpha(0.45),
            format!("{} → {}: {}", l.names[*i], l.names[*j], fmt(*v)),
        );
    }
    for i in 0..n {
        let b = start[i] + size[i] * k;
        sc.shape(
            &wedge(c, r * 0.95, r, start[i], b),
            s.color(i),
            None,
            format!("{}: {}", l.names[i], fmt(size[i])),
        );
        let m = (start[i] + b) / 2.0;
        let align = if m.sin() > 0.1 {
            Align::Left
        } else if m.sin() < -0.1 {
            Align::Right
        } else {
            Align::Center
        };
        sc.text(
            polar(c, r + 10.0, m),
            fit(&l.names[i], 11.0, 110.0),
            11.0,
            align,
            sc.theme.muted,
        );
    }
    Ok(())
}

/// Names along a line, links as arcs above it.
pub fn arc(s: &Spec, sc: &mut Scene) -> Res<()> {
    let l = links(s)?;
    let room = head(sc, s, &[]);
    let step = room.w() / l.names.len() as f64;
    let base = room.b - 24.0;
    let x = |i: usize| room.l + step * (i as f64 + 0.5);
    let big = extent(l.links.iter().map(|l| l.2)).map_or(1.0, |e| e.1);
    let far = l
        .links
        .iter()
        .map(|l| l.0.abs_diff(l.1))
        .max()
        .unwrap_or(1)
        .max(1) as f64
        * step
        / 2.0;
    let squash = ((base - room.t - 6.0) / far).min(1.0);
    for (a, b, v) in &l.links {
        let (m, r) = ((x(*a) + x(*b)) / 2.0, (x(*b) - x(*a)) / 2.0);
        let p: Vec<Point> = (0..=40)
            .map(|i| std::f64::consts::PI * i as f64 / 40.0)
            .map(|t| (m - r * t.cos(), base - r.abs() * squash * t.sin()))
            .collect();
        sc.line_tip(
            &p,
            s.color(*a).alpha(0.6),
            1.0 + 7.0 * v / big,
            format!("{} → {}: {}", l.names[*a], l.names[*b], fmt(*v)),
        );
    }
    for (i, name) in l.names.iter().enumerate() {
        sc.circle((x(i), base), 6.0, s.color(i), name.clone());
        sc.text(
            (x(i), base + 16.0),
            fit(name, 11.0, step - 4.0),
            11.0,
            Align::Center,
            sc.theme.muted,
        );
    }
    Ok(())
}

pub fn network(s: &Spec, sc: &mut Scene) -> Res<()> {
    let l = links(s)?;
    let n = l.names.len();
    if n > 400 {
        return Err("a network takes at most 400 names".into());
    }
    let room = head(sc, s, &[]).inset(24.0);
    // Springs along links, everything else pushing apart, cooling down.
    let mut p: Vec<Point> = (0..n)
        .map(|i| {
            polar(
                (0.0, 0.0),
                0.5 * (i as f64 / n as f64).sqrt(),
                i as f64 * 2.399_963,
            )
        })
        .collect();
    let ideal = 1.0 / (n as f64).sqrt();
    let rounds = if n > 150 { 120 } else { 300 };
    for round in 0..rounds {
        let mut f = vec![(0.0, 0.0); n];
        for i in 0..n {
            for j in 0..i {
                let (dx, dy) = (p[i].0 - p[j].0, p[i].1 - p[j].1);
                let k = ideal * ideal / (dx * dx + dy * dy).max(1e-6);
                f[i] = (f[i].0 + dx * k, f[i].1 + dy * k);
                f[j] = (f[j].0 - dx * k, f[j].1 - dy * k);
            }
            // A light pull to the middle keeps separate groups in view.
            f[i] = (f[i].0 - p[i].0 * 0.08, f[i].1 - p[i].1 * 0.08);
        }
        for (a, b, _) in &l.links {
            let (dx, dy) = (p[*a].0 - p[*b].0, p[*a].1 - p[*b].1);
            let k = dx.hypot(dy) / ideal;
            f[*a] = (f[*a].0 - dx * k, f[*a].1 - dy * k);
            f[*b] = (f[*b].0 + dx * k, f[*b].1 + dy * k);
        }
        let heat = 0.1 * (1.0 - round as f64 / rounds as f64) + 0.001;
        for (p, f) in p.iter_mut().zip(&f) {
            let d = f.0.hypot(f.1).max(1e-9);
            *p = (p.0 + f.0 / d * d.min(heat), p.1 + f.1 / d * d.min(heat));
        }
    }
    let (x0, x1) = extent(p.iter().map(|p| p.0)).unwrap_or((0.0, 1.0));
    let (y0, y1) = extent(p.iter().map(|p| p.1)).unwrap_or((0.0, 1.0));
    let at = |i: usize| {
        (
            room.l + room.w() * (p[i].0 - x0) / (x1 - x0).max(1e-9),
            room.t + room.h() * (p[i].1 - y0) / (y1 - y0).max(1e-9),
        )
    };
    let big = extent(l.links.iter().map(|l| l.2)).map_or(1.0, |e| e.1);
    let th = sc.theme.clone();
    for (a, b, v) in &l.links {
        sc.line_tip(
            &[at(*a), at(*b)],
            th.muted.alpha(0.55),
            0.8 + 3.0 * v / big,
            format!("{} → {}: {}", l.names[*a], l.names[*b], fmt(*v)),
        );
    }
    let degree: Vec<usize> = (0..n)
        .map(|i| l.links.iter().filter(|x| x.0 == i || x.1 == i).count())
        .collect();
    let top = *degree.iter().max().unwrap_or(&1) as f64;
    for i in 0..n {
        let r = 4.0 + 10.0 * (degree[i] as f64 / top).sqrt();
        sc.circle(
            at(i),
            r,
            s.color(i),
            format!("{}: {} links", l.names[i], degree[i]),
        );
        if n <= 80 {
            sc.text(
                (at(i).0, at(i).1 + r + 8.0),
                fit(&l.names[i], 11.0, 100.0),
                11.0,
                Align::Center,
                th.text,
            );
        }
    }
    Ok(())
}

/// Rows as ribbons through columns of names: a Sankey diagram of who has what.
pub fn parallel_sets(s: &Spec, sc: &mut Scene) -> Res<()> {
    let mut cols = s.list("levels");
    if cols.is_empty() {
        cols =
            s.t.names
                .iter()
                .filter(|n| s.t.kind(n) == Kind::Text)
                .cloned()
                .collect();
    }
    if cols.len() < 2 {
        return Err("parallel sets need at least two columns of names".into());
    }
    let v = s
        .value()
        .ok()
        .filter(|v| !cols.contains(v))
        .map(|v| s.t.num(&v))
        .transpose()?
        .unwrap_or(vec![1.0; s.t.rows]);
    let text: Vec<Vec<String>> = cols.iter().map(|c| s.t.text(c)).collect::<Res<_>>()?;
    let sets: Vec<Vec<String>> = text.iter().map(|t| unique(t)).collect();
    let total: f64 = v.iter().filter(|v| **v > 0.0).sum();
    if total <= 0.0 {
        return Err("there is nothing above zero to show".into());
    }
    let mut room = head(sc, s, &named(s, &sets[0]));
    room.t += 18.0;
    let gap = 8.0;
    let most = sets.iter().map(Vec::len).max().unwrap_or(1) as f64;
    let k = (room.h() - gap * (most - 1.0)).max(10.0) / total;
    let x = |c: usize| room.l + (room.w() - 12.0) * c as f64 / (cols.len() - 1) as f64;
    let slot = |c: usize, r: usize| sets[c].iter().position(|n| *n == text[c][r]).unwrap_or(0);
    let top: Vec<Vec<f64>> = (0..cols.len())
        .map(|c| {
            let mut at = room.t;
            (0..sets[c].len())
                .map(|i| {
                    let y = at;
                    at += gap
                        + k * (0..v.len())
                            .filter(|r| slot(c, *r) == i)
                            .map(|r| v[r].max(0.0))
                            .sum::<f64>();
                    y
                })
                .collect()
        })
        .collect();
    for c in 0..cols.len() - 1 {
        // One ribbon per first name and pair, so that colours stay together.
        let mut sum: std::collections::BTreeMap<(usize, usize, usize), f64> = Default::default();
        (0..v.len()).filter(|r| v[*r] > 0.0).for_each(|r| {
            *sum.entry((slot(c, r), slot(c + 1, r), slot(0, r)))
                .or_default() += v[r]
        });
        let (mut a, mut b) = (top[c].clone(), top[c + 1].clone());
        for ((i, j, first), v) in sum {
            let h = v * k;
            let (p, q) = ((x(c) + 12.0, a[i]), (x(c + 1), b[j]));
            a[i] += h;
            b[j] += h;
            let m = (p.0 + q.0) / 2.0;
            let side = |d: f64| {
                (0..=16)
                    .map(move |t| {
                        curve(
                            (p.0, p.1 + d),
                            (m, p.1 + d),
                            (m, q.1 + d),
                            (q.0, q.1 + d),
                            t as f64 / 16.0,
                        )
                    })
                    .collect::<Vec<Point>>()
            };
            let mut ring = side(0.0);
            ring.extend(side(h).into_iter().rev());
            sc.poly(
                &ring,
                s.color(first).alpha(0.45),
                format!(
                    "{} → {} ({})\n{} ({}%)",
                    sets[c][i],
                    sets[c + 1][j],
                    sets[0][first],
                    fmt(v),
                    fmt(v / total * 100.0)
                ),
            );
        }
    }
    let th = sc.theme.clone();
    for c in 0..cols.len() {
        let end = c == cols.len() - 1;
        let align = if c == 0 {
            Align::Left
        } else if end {
            Align::Right
        } else {
            Align::Center
        };
        sc.label(
            (if end { x(c) + 12.0 } else { x(c) }, room.t - 12.0),
            cols[c].clone(),
            12.0,
            align,
            th.muted,
            true,
        );
        for (i, name) in sets[c].iter().enumerate() {
            let h = k
                * (0..v.len())
                    .filter(|r| slot(c, *r) == i)
                    .map(|r| v[r].max(0.0))
                    .sum::<f64>();
            sc.rect(
                (x(c), top[c][i]),
                (x(c) + 12.0, top[c][i] + h),
                th.muted,
                format!("{name}: {}", fmt(h / k)),
            );
            let (px, align) = if end {
                (x(c) - 5.0, Align::Right)
            } else {
                (x(c) + 17.0, Align::Left)
            };
            sc.text(
                (px, top[c][i] + h / 2.0),
                fit(name, 12.0, 130.0),
                12.0,
                align,
                th.text,
            );
        }
    }
    Ok(())
}

fn stages(s: &Spec, sc: &mut Scene, up: bool) -> Res<()> {
    let mut p = parts(s)?;
    if up {
        p.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
    let room = head(sc, s, &[]);
    let top = extent(p.iter().map(|p| p.1)).map_or(1.0, |e| e.1);
    let (h, mid) = (room.h() / p.len() as f64, room.l + room.w() * 0.36);
    let half = room.w() * 0.34;
    let wide = |v: f64| half * v / top;
    let th = sc.theme.clone();
    for (i, (name, v)) in p.iter().enumerate() {
        let y = room.t + h * i as f64;
        let (a, b) = if up {
            // A true pyramid: the shape's sides are straight, its slices equally tall.
            (
                half * i as f64 / p.len() as f64,
                half * (i + 1) as f64 / p.len() as f64,
            )
        } else {
            (wide(*v), wide(p.get(i + 1).map_or(*v, |n| n.1)))
        };
        let first = p[0].1;
        let mut tip = format!("{name}: {}", fmt(*v));
        if !up && i > 0 {
            tip += &format!(
                "\n{}% of the first, {}% of the one before",
                fmt(v / first * 100.0),
                fmt(v / p[i - 1].1 * 100.0)
            );
        }
        sc.poly(
            &[
                (mid - a, y + 1.0),
                (mid + a, y + 1.0),
                (mid + b, y + h - 1.0),
                (mid - b, y + h - 1.0),
            ],
            s.color(i),
            tip,
        );
        let x = room.l + room.w() * 0.85;
        sc.text(
            (x, y + h / 2.0 - 7.0),
            fit(name, 12.0, room.w() * 0.28),
            12.0,
            Align::Center,
            th.text,
        );
        let share = if up || i == 0 {
            fmt(*v)
        } else {
            format!(
                "{} ({}%)",
                fmt(*v),
                fmt((v / first * 1000.0).round() / 10.0)
            )
        };
        sc.text((x, y + h / 2.0 + 8.0), share, 11.0, Align::Center, th.muted);
    }
    Ok(())
}

pub fn funnel(s: &Spec, sc: &mut Scene) -> Res<()> {
    stages(s, sc, false)
}
pub fn pyramid(s: &Spec, sc: &mut Scene) -> Res<()> {
    stages(s, sc, true)
}

/// Words sized by weight, placed along a spiral where they fit.
pub fn words(s: &Spec, sc: &mut Scene) -> Res<()> {
    let mut p = parts(s)?;
    p.sort_by(|a, b| b.1.total_cmp(&a.1));
    p.truncate(150);
    let room = head(sc, s, &[]);
    let top = p[0].1;
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut left_out = 0;
    let c = room.mid();
    for (i, (w, v)) in p.iter().enumerate() {
        let size = 11.0 + (room.h() * 0.18 - 11.0).max(0.0) * (v / top).sqrt();
        let (hw, hh) = (text_width(w, size) / 2.0 + 2.0, size * 0.6);
        let fits = |x: f64, y: f64| {
            x - hw > room.l
                && x + hw < room.r
                && y - hh > room.t
                && y + hh < room.b
                && placed
                    .iter()
                    .all(|q| (x - q.0).abs() > hw + q.2 || (y - q.1).abs() > hh + q.3)
        };
        let spot = (0..4000)
            .map(|k| k as f64 * 0.12)
            .map(|t| (c.0 + t * 1.6 * t.cos(), c.1 + t * t.sin()))
            .find(|q| fits(q.0, q.1));
        match spot {
            Some((x, y)) => {
                placed.push((x, y, hw, hh));
                sc.label((x, y), w.clone(), size, Align::Center, s.color(i), i < 5);
                sc.rect(
                    (x - hw, y - hh),
                    (x + hw, y + hh),
                    s.color(i).alpha(0.0),
                    format!("{w}: {}", fmt(*v)),
                );
            }
            None => left_out += 1,
        }
    }
    if left_out > 0 {
        sc.note(format!("{left_out} words did not fit."));
    }
    Ok(())
}

/// Big numbers with their change.
pub fn kpi(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (names, v) = (s.t.text(&s.label()?)?, s.t.num(&s.value()?)?);
    let before = s
        .str("previous")
        .or(s.t.has("previous").then_some("previous"))
        .map(|c| s.t.num(c))
        .transpose()?;
    let room = head(sc, s, &[]);
    let n = names.len().min(24);
    let across = ((n as f64 * room.w() / room.h() / 1.8).sqrt().round() as usize).clamp(1, n);
    let down = n.div_ceil(across);
    let (w, h) = (room.w() / across as f64, room.h() / down as f64);
    let th = sc.theme.clone();
    for i in 0..n {
        let (l, t) = (
            room.l + w * (i % across) as f64,
            room.t + h * (i / across) as f64,
        );
        sc.rect(
            (l + 4.0, t + 4.0),
            (l + w - 4.0, t + h - 4.0),
            th.grid.alpha(0.6),
            None,
        );
        let m = (l + w / 2.0, t + h / 2.0);
        let text = fmt(v[i]);
        let size = (h * 0.24)
            .min((w - 24.0) / (text.len() as f64 * 0.6))
            .clamp(12.0, 44.0);
        sc.text(
            (m.0, m.1 - size * 0.95),
            fit(&names[i], 12.0, w - 20.0),
            12.0,
            Align::Center,
            th.muted,
        );
        sc.label(m, text, size, Align::Center, th.text, true);
        if let Some(b) = before
            .as_ref()
            .map(|b| b[i])
            .filter(|b| b.is_finite() && *b != 0.0)
        {
            let d = (v[i] - b) / b.abs() * 100.0;
            let c = if d >= 0.0 { th.up } else { th.down };
            sc.text(
                (m.0, m.1 + size * 0.95),
                format!(
                    "{}{}% from {}",
                    if d >= 0.0 { "+" } else { "" },
                    fmt((d * 100.0).round() / 100.0),
                    fmt(b)
                ),
                12.0,
                Align::Center,
                c,
            );
        }
    }
    if names.len() > n {
        sc.note(format!("Shows the first {n} of {}.", names.len()));
    }
    Ok(())
}

/// The rows themselves, with numbers shaded by size.
pub fn table(s: &Spec, sc: &mut Scene) -> Res<()> {
    let room = head(sc, s, &[]);
    let cols: Vec<&String> = s.t.names.iter().take(12).collect();
    let rows = (((room.h() / 22.0) as usize).max(2) - 1).min(s.t.rows);
    let w = room.w() / cols.len() as f64;
    let th = sc.theme.clone();
    for (c, name) in cols.iter().enumerate() {
        let number = s.t.kind(name) == Kind::Number;
        let (x, align) = if number {
            (room.l + w * (c + 1) as f64 - 8.0, Align::Right)
        } else {
            (room.l + w * c as f64 + 6.0, Align::Left)
        };
        sc.label(
            (x, room.t + 11.0),
            fit(name, 12.0, w - 10.0),
            12.0,
            align,
            th.muted,
            true,
        );
        let text = s.t.text(name)?;
        let v = if number { s.t.num(name)? } else { Vec::new() };
        let big = extent(v.iter().map(|v| v.abs())).map_or(1.0, |e| e.1.max(1e-12));
        for r in 0..rows {
            let y = room.t + 22.0 * (r + 1) as f64;
            if number && v[r].is_finite() {
                let c = if v[r] < 0.0 { th.down } else { th.palette[0] };
                sc.rect(
                    (x + 4.0 - (w - 8.0) * v[r].abs() / big, y + 3.0),
                    (x + 4.0, y + 19.0),
                    c.alpha(0.22),
                    None,
                );
            }
            let t = if number { fmt(v[r]) } else { text[r].clone() };
            sc.text((x, y + 11.0), fit(&t, 12.0, w - 10.0), 12.0, align, th.text);
        }
    }
    for r in 1..=rows {
        let y = room.t + 22.0 * r as f64;
        sc.line(&[(room.l, y), (room.r, y)], th.grid, 1.0);
    }
    if rows < s.t.rows || cols.len() < s.t.names.len() {
        sc.note(format!(
            "Shows {rows} of {} rows and {} of {} columns.",
            s.t.rows,
            cols.len(),
            s.t.names.len()
        ));
    }
    Ok(())
}
