//! Hierarchies: parts of parts.

use crate::axes::{Area, extent, head};
use crate::radial::{polar, wedge};
use crate::scene::{Align, Color, Point, Scene, fit, text_width};
use crate::spec::{Kind, Res, Spec, fmt};
use std::f64::consts::TAU;

pub struct Node {
    pub name: String,
    pub value: f64,
    /// What colours it, when that is not its branch.
    pub tint: f64,
    pub kids: Vec<usize>,
    pub depth: usize,
    /// Which child of the root it is under.
    pub branch: usize,
}

/// Node 0 is the root. From `levels` (columns from outer to inner) or `label` and `parent`.
pub fn build(s: &Spec, sizes: bool) -> Res<Vec<Node>> {
    let new = |name: &str, depth| Node {
        name: name.into(),
        value: f64::NAN,
        tint: f64::NAN,
        kids: Vec::new(),
        depth,
        branch: 0,
    };
    let mut n = vec![new(s.str("root").unwrap_or("All"), 0)];
    let value = match s.value() {
        Ok(v) => Some(s.t.num(&v)?),
        Err(e) if sizes => return Err(e),
        Err(_) => None,
    };
    let tint = s.str("tint").map(|c| s.t.num(c)).transpose()?;
    let mut levels = s.list("levels");
    let parent = s.str("parent").or(s.t.has("parent").then_some("parent"));
    if levels.is_empty() && parent.is_none() {
        levels =
            s.t.names
                .iter()
                .filter(|n| s.t.kind(n) == Kind::Text)
                .cloned()
                .collect();
    }
    if !levels.is_empty() {
        let cols: Vec<Vec<String>> = levels.iter().map(|l| s.t.text(l)).collect::<Res<_>>()?;
        for r in 0..s.t.rows {
            let mut at = 0;
            for c in cols.iter().map(|c| c[r].as_str()).filter(|c| !c.is_empty()) {
                at = match n[at].kids.iter().find(|k| n[**k].name == c) {
                    Some(k) => *k,
                    None => {
                        let k = n.len();
                        let d = n[at].depth + 1;
                        n[at].kids.push(k);
                        n.push(new(c, d));
                        k
                    }
                };
            }
            let v = value.as_ref().map_or(1.0, |v| v[r]);
            n[at].value = if n[at].value.is_nan() {
                v
            } else {
                n[at].value + v
            };
            if let Some(t) = &tint {
                n[at].tint = t[r];
            }
        }
    } else {
        let label = s.field("label", &["name", "id", "x"], Some(Kind::Text))?;
        let (names, up) = (s.t.text(&label)?, s.t.text(parent.unwrap_or("parent"))?);
        let index: std::collections::HashMap<&str, usize> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i + 1))
            .collect();
        if index.len() != names.len() {
            return Err(
                "two rows have the same name; names must differ when rows name their parent".into(),
            );
        }
        for (i, name) in names.iter().enumerate() {
            let mut node = new(name, 0);
            node.value = value.as_ref().map_or(f64::NAN, |v| v[i]);
            node.tint = tint.as_ref().map_or(f64::NAN, |t| t[i]);
            n.push(node);
        }
        for (i, p) in up.iter().enumerate() {
            let p = if p.is_empty() {
                0
            } else {
                *index.get(p.as_str()).ok_or_else(|| {
                    format!(
                        "\"{}\" has the parent \"{p}\", which is not a row",
                        names[i]
                    )
                })?
            };
            n[p].kids.push(i + 1);
        }
    }
    // Depths from the top; what is not reached goes round in a circle.
    let mut order = vec![0];
    let mut i = 0;
    while i < order.len() {
        let at = order[i];
        for (b, k) in n[at].kids.clone().into_iter().enumerate() {
            n[k].depth = n[at].depth + 1;
            n[k].branch = if at == 0 { b } else { n[at].branch };
            order.push(k);
        }
        i += 1;
    }
    if order.len() != n.len() {
        return Err("some rows are each other's parents".into());
    }
    if n.iter().map(|n| n.depth).max() > Some(40) {
        return Err("the hierarchy is more than 40 levels deep".into());
    }
    for i in order.into_iter().rev() {
        if !n[i].kids.is_empty() {
            n[i].value = n[i]
                .kids
                .iter()
                .map(|k| n[*k].value.max(0.0))
                .filter(|v| v.is_finite())
                .sum();
        } else if sizes && n[i].value.is_nan() {
            n[i].value = 0.0;
        }
    }
    if sizes && n[0].value <= 0.0 {
        return Err("the sizes must add up to more than zero".into());
    }
    // One thing at the top is the root already.
    if n[0].kids.len() == 1 && !n[n[0].kids[0]].kids.is_empty() && s.str("root").is_none() {
        let k = n[0].kids[0];
        let one = n.remove(k);
        n[0] = Node { depth: 0, ..one };
        // Everything after the one that moved is a place earlier now.
        n.iter_mut()
            .flat_map(|n| &mut n.kids)
            .filter(|c| **c > k)
            .for_each(|c| *c -= 1);
        let mut order = vec![0];
        while let Some(at) = order.pop() {
            for (b, c) in n[at].kids.clone().into_iter().enumerate() {
                n[c].depth = n[at].depth + 1;
                n[c].branch = if at == 0 { b } else { n[at].branch };
                order.push(c);
            }
        }
    }
    Ok(n)
}

/// By branch, paler further in; or by the tint column, falling to rising.
fn colors(s: &Spec, sc: &Scene, n: &[Node]) -> impl Fn(usize) -> Color + use<> {
    let th = sc.theme.clone();
    let big = extent(n.iter().map(|n| n.tint.abs())).map(|e| e.1.max(1e-12));
    let v: Vec<Color> = n
        .iter()
        .map(|n| match big {
            Some(b) if n.tint.is_finite() => th.diverging(n.tint / b),
            Some(_) => th.grid,
            None if n.depth == 0 => th.grid,
            None => th.bg.mix(
                s.color(n.branch),
                1.0 - 0.18 * (n.depth as f64 - 1.0).min(3.0),
            ),
        })
        .collect();
    move |i| v[i]
}

fn path_tip(n: &[Node], up: &[usize], i: usize) -> String {
    let mut names = vec![n[i].name.as_str()];
    let mut at = i;
    while at != 0 && up[at] != 0 {
        at = up[at];
        names.push(&n[at].name);
    }
    names.reverse();
    let mut t = names.join(" › ");
    if n[i].value.is_finite() {
        t += &format!("\n{}", fmt(n[i].value));
        if n[0].value > 0.0 {
            t += &format!(" ({}%)", fmt(n[i].value / n[0].value * 100.0));
        }
    }
    if n[i].tint.is_finite() {
        t += &format!("\n{}", fmt(n[i].tint));
    }
    t
}

fn parents(n: &[Node]) -> Vec<usize> {
    let mut up = vec![0; n.len()];
    n.iter()
        .enumerate()
        .for_each(|(i, x)| x.kids.iter().for_each(|k| up[*k] = i));
    up
}

fn by_size(n: &[Node], i: usize) -> Vec<usize> {
    let mut k: Vec<usize> = n[i]
        .kids
        .iter()
        .copied()
        .filter(|k| n[*k].value > 0.0)
        .collect();
    k.sort_by(|a, b| n[*b].value.total_cmp(&n[*a].value));
    k
}

/// Split a rectangle into parts as square as can be; each area is the part's share.
pub fn squarify(values: &[f64], mut a: Area) -> Vec<Area> {
    let total: f64 = values.iter().sum();
    let scale = a.w() * a.h() / total.max(1e-300);
    let mut out = Vec::with_capacity(values.len());
    let mut i = 0;
    while i < values.len() {
        let side = a.w().min(a.h()).max(1e-9);
        let worst = |sum: f64, lo: f64, hi: f64| {
            let sq = side * side;
            (sq * hi / (sum * sum)).max(sum * sum / (sq * lo))
        };
        let first = values[i] * scale;
        let (mut sum, mut j) = (first, i + 1);
        while j < values.len() {
            let v = values[j] * scale;
            if worst(sum + v, v, first) > worst(sum, values[j - 1] * scale, first) {
                break;
            }
            sum += v;
            j += 1;
        }
        let thick = sum / side;
        let mut at = 0.0;
        for v in &values[i..j] {
            let long = v * scale / thick.max(1e-300);
            out.push(if a.w() >= a.h() {
                Area {
                    l: a.l,
                    r: a.l + thick,
                    t: a.t + at,
                    b: a.t + at + long,
                }
            } else {
                Area {
                    t: a.t,
                    b: a.t + thick,
                    l: a.l + at,
                    r: a.l + at + long,
                }
            });
            at += long;
        }
        if a.w() >= a.h() {
            a.l += thick
        } else {
            a.t += thick
        }
        i = j;
    }
    out
}

pub fn treemap(s: &Spec, sc: &mut Scene) -> Res<()> {
    let n = build(s, true)?;
    let (up, color) = (parents(&n), colors(s, sc, &n));
    let room = head(sc, s, &[]);
    let bg = sc.theme.bg;
    let mut todo = vec![(0, room)];
    while let Some((i, a)) = todo.pop() {
        let kids = by_size(&n, i);
        let sizes: Vec<f64> = kids.iter().map(|k| n[*k].value).collect();
        for (k, b) in kids.into_iter().zip(squarify(&sizes, a)) {
            if b.w() < 0.5 || b.h() < 0.5 {
                continue;
            }
            let rect = vec![(b.l, b.t), (b.r, b.t), (b.r, b.b), (b.l, b.b)];
            sc.shape(&[rect], color(k), Some(bg), path_tip(&n, &up, k));
            let ink = color(k).ink();
            if n[k].kids.is_empty() {
                if b.h() > 16.0 {
                    let c = b.mid();
                    let two = b.h() > 34.0;
                    sc.label(
                        (c.0, c.1 - if two { 7.0 } else { 0.0 }),
                        fit(&n[k].name, 12.0, b.w() - 6.0),
                        12.0,
                        Align::Center,
                        ink,
                        true,
                    );
                    let v = if n[k].tint.is_finite() {
                        n[k].tint
                    } else {
                        n[k].value
                    };
                    let v = fmt(v);
                    if two && text_width(&v, 11.0) < b.w() - 6.0 {
                        sc.text((c.0, c.1 + 8.0), v, 11.0, Align::Center, ink);
                    }
                }
            } else {
                let named = b.h() > 40.0 && b.w() > 30.0;
                if named {
                    sc.label(
                        (b.l + 5.0, b.t + 9.0),
                        fit(&n[k].name, 11.0, b.w() - 8.0),
                        11.0,
                        Align::Left,
                        ink,
                        true,
                    );
                }
                let inner = Area {
                    t: b.t + if named { 18.0 } else { 1.0 },
                    l: b.l + 1.0,
                    r: b.r - 1.0,
                    b: b.b - 1.0,
                };
                if inner.w() > 1.0 && inner.h() > 1.0 {
                    todo.push((k, inner));
                }
            }
        }
    }
    Ok(())
}

pub fn sunburst(s: &Spec, sc: &mut Scene) -> Res<()> {
    let n = build(s, true)?;
    let (up, color) = (parents(&n), colors(s, sc, &n));
    let room = head(sc, s, &[]);
    let deep = n.iter().map(|n| n.depth).max().unwrap_or(1) as f64;
    let (c, step, bg) = (room.mid(), room.radius() / (deep + 0.6), sc.theme.bg);
    let mut todo = vec![(0, 0.0, TAU)];
    while let Some((i, a, b)) = todo.pop() {
        let mut at = a;
        for k in by_size(&n, i) {
            let turn = (b - a) * n[k].value / n[i].value;
            let r = step * (n[k].depth as f64 - 0.4);
            sc.shape(
                &wedge(c, r, r + step, at, at + turn),
                color(k),
                Some(bg),
                path_tip(&n, &up, k),
            );
            if turn * (r + step / 2.0) > 14.0 {
                let wide = if turn > 1.0 {
                    step
                } else {
                    (step * 0.95).min(turn * (r + step / 2.0) * 3.0)
                };
                sc.text(
                    polar(c, r + step / 2.0, at + turn / 2.0),
                    fit(&n[k].name, 11.0, wide),
                    11.0,
                    Align::Center,
                    color(k).ink(),
                );
            }
            todo.push((k, at, at + turn));
            at += turn;
        }
    }
    sc.label(
        c,
        fit(&n[0].name, 12.0, step),
        12.0,
        Align::Center,
        sc.theme.text,
        true,
    );
    Ok(())
}

pub fn icicle(s: &Spec, sc: &mut Scene) -> Res<()> {
    let n = build(s, true)?;
    let (up, color) = (parents(&n), colors(s, sc, &n));
    let room = head(sc, s, &[]);
    let rows = n.iter().map(|n| n.depth).max().unwrap_or(0) as f64 + 1.0;
    let (h, bg) = (room.h() / rows, sc.theme.bg);
    let mut todo = vec![(0, room.l, room.r)];
    while let Some((i, a, b)) = todo.pop() {
        let t = room.t + h * n[i].depth as f64;
        sc.shape(
            &[vec![(a, t), (b, t), (b, t + h), (a, t + h)]],
            color(i),
            Some(bg),
            path_tip(&n, &up, i),
        );
        sc.text(
            ((a + b) / 2.0, t + h / 2.0),
            fit(&n[i].name, 12.0, b - a - 4.0),
            12.0,
            Align::Center,
            color(i).ink(),
        );
        let mut at = a;
        for k in by_size(&n, i) {
            let w = (b - a) * n[k].value / n[i].value;
            if w > 0.3 {
                todo.push((k, at, at + w));
            }
            at += w;
        }
    }
    Ok(())
}

/// Circles touching without overlap, the first in the middle. Returns centres and the
/// radius around them all.
fn pack(r: &[f64]) -> (Vec<Point>, f64) {
    let mut c: Vec<Point> = Vec::new();
    for i in 0..r.len() {
        let p = match i {
            0 => (0.0, 0.0),
            1 => (r[0] + r[1], 0.0),
            _ => {
                let mut best = (f64::INFINITY, (0.0, 0.0));
                for a in 0..i {
                    for b in a + 1..i {
                        // Where a circle touches both of these.
                        let (da, db) = (r[a] + r[i], r[b] + r[i]);
                        let (dx, dy) = (c[b].0 - c[a].0, c[b].1 - c[a].1);
                        let d = dx.hypot(dy);
                        if d > da + db || d < 1e-9 {
                            continue;
                        }
                        let x = (da * da - db * db + d * d) / (2.0 * d);
                        let y = (da * da - x * x).max(0.0).sqrt();
                        for y in [y, -y] {
                            let p = (
                                c[a].0 + (dx * x - dy * y) / d,
                                c[a].1 + (dy * x + dx * y) / d,
                            );
                            let far = p.0.hypot(p.1);
                            if far < best.0
                                && (0..i).all(|k| {
                                    (c[k].0 - p.0).hypot(c[k].1 - p.1) >= r[k] + r[i] - 1e-6
                                })
                            {
                                best = (far, p);
                            }
                        }
                    }
                }
                best.1
            }
        };
        c.push(p);
    }
    // Move the middle of the box to the origin, then measure.
    let (x0, x1) =
        extent(c.iter().zip(r).flat_map(|(c, r)| [c.0 - r, c.0 + r])).unwrap_or((0.0, 0.0));
    let (y0, y1) =
        extent(c.iter().zip(r).flat_map(|(c, r)| [c.1 - r, c.1 + r])).unwrap_or((0.0, 0.0));
    c.iter_mut()
        .for_each(|c| *c = (c.0 - (x0 + x1) / 2.0, c.1 - (y0 + y1) / 2.0));
    let out = c
        .iter()
        .zip(r)
        .map(|(c, r)| c.0.hypot(c.1) + r)
        .fold(0.0, f64::max);
    (c, out)
}

pub fn circle_pack(s: &Spec, sc: &mut Scene) -> Res<()> {
    let n = build(s, true)?;
    if n.iter().any(|n| n.kids.len() > 80) {
        return Err("circle packing takes at most 80 circles in one group; try a treemap".into());
    }
    let (up, color) = (parents(&n), colors(s, sc, &n));
    // Radii from the leaves up, then places from the top down.
    let mut r = vec![0.0; n.len()];
    let mut place = vec![(0.0, 0.0); n.len()];
    let mut order: Vec<usize> = (0..n.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(n[*i].depth));
    let gap = n[0].value.sqrt() * 0.008;
    for i in &order {
        let kids = by_size(&n, *i);
        if kids.is_empty() {
            r[*i] = n[*i].value.max(0.0).sqrt();
        } else {
            let (c, out) = pack(&kids.iter().map(|k| r[*k] + gap).collect::<Vec<_>>());
            kids.iter().zip(c).for_each(|(k, c)| place[*k] = c);
            r[*i] = out + gap;
        }
    }
    let room = head(sc, s, &[]);
    let k = room.radius() / r[0];
    let th = sc.theme.clone();
    place[0] = room.mid();
    for i in order
        .into_iter()
        .rev()
        .filter(|i| *i == 0 || n[*i].value > 0.0)
    {
        if i != 0 {
            let p = place[up[i]];
            place[i] = (p.0 + place[i].0 * k, p.1 + place[i].1 * k);
        }
        let leaf = n[i].kids.is_empty();
        sc.shape(
            &wedge(place[i], 0.0, r[i] * k, 0.0, TAU),
            if leaf { color(i) } else { th.grid.alpha(0.5) },
            (!leaf).then_some(th.muted),
            path_tip(&n, &up, i),
        );
        if leaf {
            sc.text(
                place[i],
                fit(&n[i].name, 11.0, r[i] * k * 1.8),
                11.0,
                Align::Center,
                color(i).ink(),
            );
        }
    }
    Ok(())
}

/// Leaves evenly spread, each parent in the middle of its children.
fn spread(n: &[Node]) -> (Vec<f64>, f64) {
    let mut y = vec![0.0; n.len()];
    let mut next = 0.0;
    let mut todo = vec![(0, false)];
    while let Some((i, done)) = todo.pop() {
        if n[i].kids.is_empty() {
            y[i] = next;
            next += 1.0;
        } else if done {
            y[i] = (y[n[i].kids[0]] + y[n[i].kids[n[i].kids.len() - 1]]) / 2.0;
        } else {
            todo.push((i, true));
            todo.extend(n[i].kids.iter().rev().map(|k| (*k, false)));
        }
    }
    (y, next)
}

fn branches(s: &Spec, sc: &mut Scene, square: bool) -> Res<()> {
    let n = build(s, false)?;
    let (up, color) = (parents(&n), colors(s, sc, &n));
    let (y, leaves) = spread(&n);
    let room = head(sc, s, &[]);
    let th = sc.theme.clone();
    let deep = n.iter().map(|n| n.depth).max().unwrap_or(1).max(1) as f64;
    let size = (room.h() / leaves * 0.75).clamp(6.0, 12.0);
    let wide = n
        .iter()
        .filter(|n| n.kids.is_empty())
        .map(|n| text_width(&n.name, size))
        .fold(0.0, f64::max)
        .min(room.w() * 0.3)
        + 12.0;
    let left = text_width(&n[0].name, size).min(90.0) + 12.0;
    let at = |i: usize| {
        (
            room.l + left + (room.w() - left - wide) * n[i].depth as f64 / deep,
            room.t + room.h() * (y[i] + 0.5) / leaves,
        )
    };
    for i in 1..n.len() {
        let (p, q) = (at(up[i]), at(i));
        let m = (p.0 + q.0) / 2.0;
        let line = if square {
            vec![p, (m, p.1), (m, q.1), q]
        } else {
            (0..=16)
                .map(|k| curve(p, (m, p.1), (m, q.1), q, k as f64 / 16.0))
                .collect()
        };
        sc.line(&line, th.muted.alpha(0.7), 1.2);
    }
    for i in 0..n.len() {
        let (p, leaf) = (at(i), n[i].kids.is_empty());
        sc.circle(
            p,
            4.0,
            if i == 0 { th.text } else { color(i) },
            path_tip(&n, &up, i),
        );
        let (x, align) = if leaf {
            (p.0 + 8.0, Align::Left)
        } else {
            (p.0 - 8.0, Align::Right)
        };
        let room = if leaf {
            wide
        } else if i == 0 {
            left
        } else {
            (room.w() - left - wide) / deep - 14.0
        };
        sc.text(
            (x, p.1 - if leaf || i == 0 { 0.0 } else { 8.0 }),
            fit(&n[i].name, size, room),
            size,
            align,
            th.text,
        );
    }
    Ok(())
}

/// A point of a cubic Bézier curve.
pub fn curve(a: Point, b: Point, c: Point, d: Point, t: f64) -> Point {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (
        a.0 * w[0] + b.0 * w[1] + c.0 * w[2] + d.0 * w[3],
        a.1 * w[0] + b.1 * w[1] + c.1 * w[2] + d.1 * w[3],
    )
}

pub fn tree(s: &Spec, sc: &mut Scene) -> Res<()> {
    branches(s, sc, false)
}
pub fn dendrogram(s: &Spec, sc: &mut Scene) -> Res<()> {
    branches(s, sc, true)
}

/// Boxes from the top down.
pub fn org(s: &Spec, sc: &mut Scene) -> Res<()> {
    let n = build(s, false)?;
    let (up, color) = (parents(&n), colors(s, sc, &n));
    let (x, leaves) = spread(&n);
    let room = head(sc, s, &[]);
    let rows = n.iter().map(|n| n.depth).max().unwrap_or(0) as f64 + 1.0;
    let (w, h) = (
        (room.w() / leaves - 8.0).min(150.0),
        (room.h() / rows * 0.5).min(44.0),
    );
    let at = |i: usize| {
        (
            room.l + room.w() * (x[i] + 0.5) / leaves,
            room.t + room.h() * (n[i].depth as f64 + 0.5) / rows,
        )
    };
    let th = sc.theme.clone();
    for i in 1..n.len() {
        let (p, q) = (at(up[i]), at(i));
        let m = (p.1 + q.1) / 2.0;
        sc.line(&[p, (p.0, m), (q.0, m), q], th.muted, 1.2);
    }
    for i in 0..n.len() {
        let (c, col) = (at(i), if i == 0 { s.color(0) } else { color(i) });
        sc.rect(
            (c.0 - w / 2.0, c.1 - h / 2.0),
            (c.0 + w / 2.0, c.1 + h / 2.0),
            col,
            path_tip(&n, &up, i),
        );
        sc.text(
            c,
            fit(&n[i].name, 12.0, w - 4.0),
            12.0,
            Align::Center,
            col.ink(),
        );
    }
    Ok(())
}
