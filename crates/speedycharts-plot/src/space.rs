//! Three dimensions, and maps drawn from the shapes supplied.

use crate::axes::{Area, Axis, Dom, Frame, extent, head, named, scale_key};
use crate::scene::{Align, Point, Scene, fit};
use crate::spec::{Kind, Res, Spec, fmt, unique};
use crate::stats::grid3;
use serde_json::Value;

/// A box seen from outside: x and y on the floor, z up.
struct View {
    turn: f64,
    tilt: f64,
    k: f64,
    c: Point,
    dom: [Axis; 3],
}

impl View {
    /// Data to the unit box around zero.
    fn unit(&self, p: [f64; 3]) -> [f64; 3] {
        [
            self.dom[0].at(p[0]),
            self.dom[1].at(p[1]),
            self.dom[2].at(p[2]),
        ]
    }
    /// The unit box to the screen, and how far away.
    fn see(&self, u: [f64; 3]) -> (Point, f64) {
        let (s, c) = self.turn.sin_cos();
        let (x, y) = (u[0] * c - u[1] * s, u[0] * s + u[1] * c);
        (
            (
                self.c.0 + self.k * x,
                self.c.1 - self.k * (u[2] * self.tilt.cos() + y * self.tilt.sin()),
            ),
            y * self.tilt.cos() - u[2] * self.tilt.sin(),
        )
    }
    fn at(&self, p: [f64; 3]) -> (Point, f64) {
        self.see(self.unit(p))
    }
}

fn view(s: &Spec, sc: &mut Scene, room: Area, dom: [Dom; 3], names: [&str; 3]) -> View {
    let axis = |dom: Dom, a, b| Axis { dom, a, b };
    let [x, y, z] = dom;
    let v = View {
        turn: s.num("rotate", 35.0).to_radians(),
        tilt: s.num("tilt", 25.0).clamp(0.0, 90.0).to_radians(),
        k: (room.w() / 1.62).min(room.h() / 1.32),
        c: room.mid(),
        dom: [axis(x, -0.5, 0.5), axis(y, -0.5, 0.5), axis(z, -0.35, 0.35)],
    };
    let th = sc.theme.clone();
    // Name and mark each floor axis along its nearer edge.
    let near = |along: usize| {
        let mid = |side: f64| {
            if along == 0 {
                v.see([0.0, side, -0.35]).1
            } else {
                v.see([side, 0.0, -0.35]).1
            }
        };
        if mid(-0.5) <= mid(0.5) { -0.5 } else { 0.5 }
    };
    for along in 0..2 {
        let side = near(along);
        let on = |t: f64, w: f64| {
            if along == 0 {
                [t, w, -0.35]
            } else {
                [w, t, -0.35]
            }
        };
        let ticks = v.dom[along].ticks(5.0);
        let skip = ticks.len().div_ceil(8);
        for (t, text) in ticks.iter().step_by(skip) {
            let u = v.dom[along].at(*t);
            sc.line(&[v.see(on(u, -0.5)).0, v.see(on(u, 0.5)).0], th.grid, 1.0);
            sc.text(
                v.see(on(u, side * 1.13)).0,
                fit(text, 10.0, 60.0),
                10.0,
                Align::Center,
                th.muted,
            );
        }
        sc.text(
            v.see(on(0.0, side * 1.32)).0,
            names[along],
            11.0,
            Align::Center,
            th.text,
        );
    }
    let floor = [
        (-0.5, -0.5),
        (0.5, -0.5),
        (0.5, 0.5),
        (-0.5, 0.5),
        (-0.5, -0.5),
    ];
    sc.line(&floor.map(|(x, y)| v.see([x, y, -0.35]).0), th.muted, 1.0);
    // The upright axis stands at the corner furthest left.
    let corner = floor[..4]
        .iter()
        .copied()
        .min_by(|a, b| {
            v.see([a.0, a.1, 0.0])
                .0
                .0
                .total_cmp(&v.see([b.0, b.1, 0.0]).0.0)
        })
        .unwrap_or(floor[0]);
    sc.line(
        &[
            v.see([corner.0, corner.1, -0.35]).0,
            v.see([corner.0, corner.1, 0.35]).0,
        ],
        th.muted,
        1.0,
    );
    for (t, text) in v.dom[2].ticks(5.0) {
        let p = v.see([corner.0, corner.1, v.dom[2].at(t)]).0;
        sc.line(&[p, (p.0 - 4.0, p.1)], th.muted, 1.0);
        sc.text((p.0 - 7.0, p.1), text, 10.0, Align::Right, th.muted);
    }
    let p = v.see([corner.0, corner.1, 0.35]).0;
    sc.text((p.0, p.1 - 12.0), names[2], 11.0, Align::Center, th.text);
    v
}

pub fn surface(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (gx, gy, z) = grid3(s)?;
    let (lo, hi) = extent(z.concat()).unwrap_or((0.0, 1.0));
    let th = sc.theme.clone();
    // From one colour through a second, so that heights read apart.
    let color = |v: f64| {
        let t = ((v - lo) / (hi - lo).max(1e-300)).clamp(0.0, 1.0);
        if t < 0.5 {
            th.palette[0].mix(th.palette[2], t * 2.0)
        } else {
            th.palette[2].mix(th.palette[1], t * 2.0 - 1.0)
        }
    };
    let room = head(sc, s, &[]);
    let room = scale_key(sc, room, &fmt(lo), &fmt(hi), |t| color(lo + (hi - lo) * t));
    let names = [
        s.str("x").unwrap_or("x"),
        s.str("y").unwrap_or("y"),
        s.str("value").unwrap_or("z"),
    ];
    let (x, y) = (
        Dom::Num(gx[0], gx[gx.len() - 1]),
        Dom::Num(gy[0], gy[gy.len() - 1]),
    );
    let v = view(s, sc, room, [x, y, Dom::around([lo, hi], false)], names);
    let mut quads = Vec::new();
    for j in 0..gy.len() - 1 {
        for i in 0..gx.len() - 1 {
            let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
            let p = c.map(|(i, j)| v.at([gx[i], gy[j], z[j][i]]));
            let mean = c.iter().map(|(i, j)| z[*j][*i]).sum::<f64>() / 4.0;
            quads.push((
                p.iter().map(|p| p.1).sum::<f64>(),
                p.map(|p| p.0),
                mean,
                (i, j),
            ));
        }
    }
    quads.sort_by(|a, b| b.0.total_cmp(&a.0));
    let lines = quads.len() < 2500;
    for (_, p, mean, (i, j)) in quads {
        let c = color(mean);
        let edge = if lines { c.mix(th.bg, 0.35) } else { c };
        sc.shape(
            &[p.to_vec()],
            c,
            Some(edge),
            format!(
                "{} {}, {} {}\n{} {}",
                names[0],
                fmt(gx[i]),
                names[1],
                fmt(gy[j]),
                names[2],
                fmt(z[j][i])
            ),
        );
    }
    Ok(())
}

fn xyz(s: &Spec) -> Res<[String; 3]> {
    let mut left: Vec<String> =
        s.t.names
            .iter()
            .filter(|n| s.t.kind(n) == Kind::Number && Some(n.as_str()) != s.str("size"))
            .cloned()
            .collect();
    let mut out = Vec::new();
    for part in ["x", "y", "z"] {
        let part = if part == "z" && s.o.contains_key("value") {
            "value"
        } else {
            part
        };
        let name = s
            .str(part)
            .map(String::from)
            .or_else(|| left.iter().find(|n| *n == part).cloned())
            .or_else(|| left.first().cloned());
        let name = name.ok_or("a 3D chart needs three columns of numbers: x, y and z")?;
        left.retain(|n| *n != name);
        out.push(name);
    }
    out.try_into()
        .map_err(|_| "a 3D chart needs three columns".into())
}

pub fn scatter3(s: &Spec, sc: &mut Scene) -> Res<()> {
    let names = xyz(s)?;
    let c: Vec<Vec<f64>> = names.iter().map(|n| s.t.num(n)).collect::<Res<_>>()?;
    let group = s.str("series").map(|g| s.t.text(g)).transpose()?;
    let groups = group.as_ref().map(|g| unique(g)).unwrap_or_default();
    let label = s.str("label").map(|l| s.t.text(l)).transpose()?;
    let room = head(sc, s, &named(s, &groups));
    let dom = [0, 1, 2].map(|i| Dom::around(c[i].iter().copied(), false));
    let v = view(s, sc, room, dom, [&names[0], &names[1], &names[2]]);
    let mut dots: Vec<(Point, f64, usize)> = (0..s.t.rows)
        .filter(|i| c.iter().all(|c| c[*i].is_finite()))
        .map(|i| {
            let (p, d) = v.at([c[0][i], c[1][i], c[2][i]]);
            (p, d, i)
        })
        .collect();
    dots.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (p, d, i) in dots {
        let g = group
            .as_ref()
            .map_or(0, |g| groups.iter().position(|n| *n == g[i]).unwrap_or(0));
        // Nearer dots are larger and stronger.
        let near = ((0.7 - d) / 1.4).clamp(0.0, 1.0);
        let who = label
            .as_ref()
            .map_or(String::new(), |l| format!("{}\n", l[i]));
        let tip = format!(
            "{who}{} {}, {} {}, {} {}",
            names[0],
            fmt(c[0][i]),
            names[1],
            fmt(c[1][i]),
            names[2],
            fmt(c[2][i])
        );
        sc.circle(p, 3.0 + 3.0 * near, s.color(g).alpha(0.5 + 0.5 * near), tip);
    }
    Ok(())
}

pub fn bars3(s: &Spec, sc: &mut Scene) -> Res<()> {
    let m = s.matrix()?;
    if m.cats.len() * m.names.len() > 2500 {
        return Err("a 3D bar chart takes at most 2,500 bars".into());
    }
    let room = head(sc, s, &[]);
    let z = Dom::around(m.values.concat(), true);
    let v = view(
        s,
        sc,
        room,
        [Dom::Band(m.cats.clone()), Dom::Band(m.names.clone()), z],
        ["", "", ""],
    );
    let (w, h) = (v.dom[0].band().abs() * 0.36, v.dom[1].band().abs() * 0.36);
    let mut order: Vec<(f64, usize, usize)> = Vec::new();
    for k in 0..m.names.len() {
        order.extend(
            (0..m.cats.len())
                .filter(|c| m.values[k][*c].is_finite())
                .map(|c| {
                    (
                        v.see([v.dom[0].at(c as f64), v.dom[1].at(k as f64), 0.0]).1,
                        k,
                        c,
                    )
                }),
        );
    }
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let bg = sc.theme.bg;
    for (_, k, c) in order {
        let (x, y) = (v.dom[0].at(c as f64), v.dom[1].at(k as f64));
        let (a, b) = (v.dom[2].at(0.0), v.dom[2].at(m.values[k][c]));
        let (lo, hi) = (a.min(b), a.max(b));
        let color = s.color(k);
        let tip = format!("{}, {}: {}", m.cats[c], m.names[k], fmt(m.values[k][c]));
        // The two sides that face the viewer, then the top.
        let sx = if v.see([-0.5, 0.0, 0.0]).1 < v.see([0.5, 0.0, 0.0]).1 {
            -w
        } else {
            w
        };
        let sy = if v.see([0.0, -0.5, 0.0]).1 < v.see([0.0, 0.5, 0.0]).1 {
            -h
        } else {
            h
        };
        let faces = [
            (
                [
                    [x + sx, y - h, lo],
                    [x + sx, y + h, lo],
                    [x + sx, y + h, hi],
                    [x + sx, y - h, hi],
                ],
                0.35,
            ),
            (
                [
                    [x - w, y + sy, lo],
                    [x + w, y + sy, lo],
                    [x + w, y + sy, hi],
                    [x - w, y + sy, hi],
                ],
                0.18,
            ),
            (
                [
                    [x - w, y - h, hi],
                    [x + w, y - h, hi],
                    [x + w, y + h, hi],
                    [x - w, y + h, hi],
                ],
                0.0,
            ),
        ];
        for (f, shade) in faces {
            sc.shape(
                &[f.map(|p| v.see(p).0).to_vec()],
                color.mix(bg, shade),
                Some(color.mix(bg, 0.5)),
                tip.clone(),
            );
        }
    }
    Ok(())
}

struct Land {
    name: String,
    rings: Vec<Vec<Point>>,
}

fn ring(v: &Value) -> Vec<Point> {
    let pair = |p: &Value| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?));
    v.as_array()
        .map(|a| a.iter().filter_map(pair).collect())
        .unwrap_or_default()
}

/// The GeoJSON in `geo`: areas with the property that names them.
fn lands(s: &Spec, wanted: &[String]) -> Res<Vec<Land>> {
    let Some(g) = s.o.get("geo") else {
        return Ok(Vec::new());
    };
    let list = g
        .get("features")
        .and_then(Value::as_array)
        .ok_or("geo must be a GeoJSON FeatureCollection")?;
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
    // The property most of the wanted names are found in, unless `key` says which.
    let key = s.str("key").map(String::from).or_else(|| {
        let mut score: std::collections::BTreeMap<&String, usize> = Default::default();
        for f in list {
            for (k, v) in f
                .get("properties")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                let hit = wanted.iter().any(|w| w.eq_ignore_ascii_case(&text(v)));
                *score.entry(k).or_default() += usize::from(hit);
            }
        }
        score.into_iter().max_by_key(|p| p.1).map(|p| p.0.clone())
    });
    let mut out = Vec::new();
    for f in list {
        let name = key
            .as_ref()
            .and_then(|k| f.get("properties")?.get(k))
            .map(text)
            .unwrap_or_default();
        let Some(geo) = f.get("geometry") else {
            continue;
        };
        let c = geo.get("coordinates").and_then(Value::as_array);
        let rings: Vec<Vec<Point>> = match geo.get("type").and_then(Value::as_str) {
            Some("Polygon") => c.into_iter().flatten().map(ring).collect(),
            Some("MultiPolygon") => c
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
                .flatten()
                .map(ring)
                .collect(),
            _ => continue,
        };
        let rings: Vec<_> = rings.into_iter().filter(|r| r.len() > 2).collect();
        if !rings.is_empty() {
            out.push(Land { name, rings });
        }
    }
    if out.is_empty() {
        Err("geo has no areas (Polygon or MultiPolygon)".into())
    } else {
        Ok(out)
    }
}

/// Longitude and latitude to the screen, with east–west true at the middle latitude.
fn project(room: Area, p: impl Iterator<Item = Point> + Clone) -> Res<Frame> {
    let (x0, x1) =
        extent(p.clone().map(|p| p.0)).ok_or("there is no longitude and latitude to place")?;
    let (y0, y1) = extent(p.map(|p| p.1)).ok_or("there is no longitude and latitude to place")?;
    if x0 < -360.0 || x1 > 360.0 || y0 < -90.0 || y1 > 90.0 {
        return Err("longitudes must be within ±360 and latitudes within ±90 degrees".into());
    }
    let wide = ((y0 + y1) / 2.0).to_radians().cos().max(0.1);
    let (w, h) = (((x1 - x0) * wide).max(1e-6), (y1 - y0).max(1e-6));
    let k = (room.w() / w).min(room.h() / h) * 0.97;
    let c = room.mid();
    Ok(Frame {
        area: room,
        x: Axis {
            dom: Dom::Num(x0, x0 + w / wide),
            a: c.0 - w * k / 2.0,
            b: c.0 + w * k / 2.0,
        },
        y: Axis {
            dom: Dom::Num(y0, y0 + h),
            a: c.1 + h * k / 2.0,
            b: c.1 - h * k / 2.0,
        },
    })
}

fn draw_land(sc: &mut Scene, f: &Frame, l: &Land, fill: crate::scene::Color, tip: String) {
    let rings: Vec<Vec<Point>> = l
        .rings
        .iter()
        .map(|r| r.iter().map(|p| f.at(p.0, p.1)).collect())
        .collect();
    let edge = sc.theme.bg;
    sc.shape(&rings, fill, Some(edge), tip);
}

/// Areas coloured by value.
pub fn choropleth(s: &Spec, sc: &mut Scene) -> Res<()> {
    let (names, v) = (s.t.text(&s.label()?)?, s.t.num(&s.value()?)?);
    let land = lands(s, &names)?;
    if land.is_empty() {
        return Err("a map needs its shapes: pass a GeoJSON FeatureCollection as \"geo\"".into());
    }
    let (lo, hi) = extent(v.iter().copied()).unwrap_or((0.0, 1.0));
    let (th, both) = (sc.theme.clone(), lo < 0.0 && hi > 0.0);
    let big = lo.abs().max(hi.abs());
    let color = |v: f64| {
        if both {
            th.diverging(v / big)
        } else {
            th.ramp(0.15 + 0.85 * (v - lo) / (hi - lo).max(1e-300))
        }
    };
    let room = head(sc, s, &[]);
    let (a, b) = if both { (-big, big) } else { (lo, hi) };
    let room = scale_key(sc, room, &fmt(a), &fmt(b), |t| color(a + (b - a) * t));
    let f = project(
        room,
        land.iter().flat_map(|l| l.rings.iter().flatten().copied()),
    )?;
    let row = |l: &Land| {
        names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&l.name))
            .filter(|i| v[*i].is_finite())
    };
    for l in &land {
        match row(l) {
            Some(i) => draw_land(sc, &f, l, color(v[i]), format!("{}: {}", l.name, fmt(v[i]))),
            None => draw_land(sc, &f, l, th.grid, format!("{}: no data", l.name)),
        }
    }
    let lost = names
        .iter()
        .filter(|n| !land.iter().any(|l| l.name.eq_ignore_ascii_case(n)))
        .count();
    if lost == names.len() {
        return Err(
            "none of the names match an area in geo; say which property holds them with \"key\""
                .into(),
        );
    }
    if lost > 0 {
        sc.note(format!("{lost} names are not on the map."));
    }
    Ok(())
}

/// Places by longitude and latitude, and routes when rows say where to.
pub fn point_map(s: &Spec, sc: &mut Scene) -> Res<()> {
    let col = |n: &str, also: &[&str]| {
        s.field(n, also, Some(Kind::Number))
            .and_then(|c| s.t.num(&c))
    };
    let (lon, lat) = (
        col("lon", &["longitude", "lng", "x"])?,
        col("lat", &["latitude", "y"])?,
    );
    let to = if s.t.has("toLon") && s.t.has("toLat") {
        Some((s.t.num("toLon")?, s.t.num("toLat")?))
    } else {
        None
    };
    let size = s
        .str("size")
        .or(s.t.has("size").then_some("size"))
        .map(|c| s.t.num(c))
        .transpose()?;
    let label = s
        .str("label")
        .or(s.t.has("label").then_some("label"))
        .map(|c| s.t.text(c))
        .transpose()?;
    let land = lands(s, &[])?;
    let ok: Vec<usize> = (0..s.t.rows)
        .filter(|i| lon[*i].is_finite() && lat[*i].is_finite())
        .collect();
    let mut all: Vec<Point> = land
        .iter()
        .flat_map(|l| l.rings.iter().flatten().copied())
        .collect();
    all.extend(ok.iter().map(|i| (lon[*i], lat[*i])));
    if let Some((x, y)) = &to {
        all.extend(
            ok.iter()
                .map(|i| (x[*i], y[*i]))
                .filter(|p| p.0.is_finite() && p.1.is_finite()),
        );
    }
    let room = head(sc, s, &[]).inset(16.0);
    let f = project(room, all.iter().copied())?;
    let th = sc.theme.clone();
    land.iter()
        .for_each(|l| draw_land(sc, &f, l, th.grid, l.name.clone()));
    let top = size
        .as_ref()
        .and_then(|z| extent(z.iter().copied()))
        .map_or(1.0, |e| e.1.max(1e-12));
    for i in ok {
        let p = f.at(lon[i], lat[i]);
        let who = label.as_ref().map_or_else(
            || format!("{}, {}", fmt(lat[i]), fmt(lon[i])),
            |l| l[i].clone(),
        );
        let big = size.as_ref().map(|z| z[i]);
        let tip = big.map_or(who.clone(), |z| format!("{who}: {}", fmt(z)));
        let part = big.map_or(0.05, |z| (z / top).clamp(0.0, 1.0));
        if let Some((x, y)) = to
            .as_ref()
            .map(|t| (t.0[i], t.1[i]))
            .filter(|p| p.0.is_finite() && p.1.is_finite())
        {
            let q = f.at(x, y);
            let m = (
                (p.0 + q.0) / 2.0 + (q.1 - p.1) * 0.18,
                (p.1 + q.1) / 2.0 - (q.0 - p.0) * 0.18,
            );
            let line: Vec<Point> = (0..=24)
                .map(|k| crate::tree::curve(p, m, m, q, k as f64 / 24.0))
                .collect();
            sc.line_tip(&line, s.color(1).alpha(0.8), 1.0 + 5.0 * part, tip.clone());
            sc.circle(q, 3.5, s.color(1), None);
        }
        let r = if to.is_some() {
            3.5
        } else {
            3.0 + 19.0 * part.sqrt()
        };
        sc.circle(p, r, s.color(0).alpha(0.7), tip);
        if label.is_some() && s.t.rows <= 60 {
            sc.text(
                (p.0, p.1 - r - 7.0),
                fit(&who, 11.0, 110.0),
                11.0,
                Align::Center,
                th.text,
            );
        }
    }
    Ok(())
}
