//! Titles, legends and x–y frames.

use crate::scene::{Align, Color, Point, Scene, fit, text_width};
use crate::spec::{Kind, Spec, civil, fixed, month_name};
use speedycharts_model::time::days_from_civil;

#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
}

impl Area {
    pub fn w(&self) -> f64 {
        self.r - self.l
    }
    pub fn h(&self) -> f64 {
        self.b - self.t
    }
    pub fn mid(&self) -> Point {
        ((self.l + self.r) / 2.0, (self.t + self.b) / 2.0)
    }
    pub fn radius(&self) -> f64 {
        self.w().min(self.h()) / 2.0
    }
    pub fn inset(&self, d: f64) -> Self {
        Self {
            l: self.l + d,
            t: self.t + d,
            r: self.r - d,
            b: self.b - d,
        }
    }
}

/// Draw the title and a legend (when it tells anything apart); returns the room left.
pub fn head(sc: &mut Scene, s: &Spec, legend: &[(String, Color)]) -> Area {
    let th = sc.theme.clone();
    let mut y = 12.0;
    if let Some(t) = s.str("title") {
        sc.label(
            (14.0, y + 10.0),
            fit(t, 16.0, sc.width - 28.0),
            16.0,
            Align::Left,
            th.text,
            true,
        );
        y += 26.0;
    }
    if let Some(t) = s.str("subtitle") {
        sc.text(
            (14.0, y + 7.0),
            fit(t, 12.0, sc.width - 28.0),
            12.0,
            Align::Left,
            th.muted,
        );
        y += 20.0;
    }
    if legend.len() > 1 {
        let mut x = 14.0;
        for (i, (name, c)) in legend.iter().enumerate() {
            let name = fit(name, 12.0, 160.0);
            let w = text_width(&name, 12.0) + 30.0;
            if x + w > sc.width - 14.0 && x > 14.0 {
                x = 14.0;
                y += 18.0;
                if y > sc.height * 0.3 {
                    sc.text(
                        (x, y + 7.0),
                        format!("and {} more", legend.len() - i),
                        12.0,
                        Align::Left,
                        th.muted,
                    );
                    break;
                }
            }
            sc.rect((x, y + 2.0), (x + 10.0, y + 12.0), *c, None);
            sc.text((x + 15.0, y + 7.0), name, 12.0, Align::Left, th.muted);
            x += w;
        }
        y += 22.0;
    }
    Area {
        l: 14.0,
        t: y + 4.0,
        r: sc.width - 14.0,
        b: sc.height - 12.0,
    }
}

pub fn named(s: &Spec, names: &[String]) -> Vec<(String, Color)> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), s.color(i)))
        .collect()
}

#[derive(Clone, Debug)]
pub enum Dom {
    Num(f64, f64),
    Log(f64, f64),
    Time(f64, f64),
    Band(Vec<String>),
}

/// The least and greatest finite value.
pub fn extent(v: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    v.into_iter()
        .filter(|v| v.is_finite())
        .fold(None, |a: Option<(f64, f64)>, v| {
            Some(a.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
        })
}

/// 1, 2 or 5 times a power of ten, at least `v`.
pub fn nice(v: f64) -> f64 {
    let v = if v > 0.0 && v.is_finite() { v } else { 1.0 };
    let ten = 10f64.powf(v.log10().floor());
    let lead = v / ten;
    ten * [1.0, 2.0, 5.0]
        .into_iter()
        .find(|n| lead <= n * 1.000_001)
        .unwrap_or(10.0)
}

impl Dom {
    /// Around values, out to round numbers. `zero` keeps zero in view.
    pub fn around(v: impl IntoIterator<Item = f64>, zero: bool) -> Self {
        let (mut lo, mut hi) = extent(v).unwrap_or((0.0, 1.0));
        if zero {
            (lo, hi) = (lo.min(0.0), hi.max(0.0));
        }
        if hi - lo <= (hi.abs() + lo.abs()) * 1e-12 {
            let d = if hi == 0.0 { 1.0 } else { hi.abs() * 0.1 };
            (lo, hi) = (lo - d, hi + d);
        }
        let step = nice((hi - lo) / 5.0);
        Self::Num(
            (lo / step + 1e-9).floor() * step,
            (hi / step - 1e-9).ceil() * step,
        )
    }

    /// The x axis of lines and points.
    pub fn of_x(kind: Kind, cats: &Option<Vec<String>>, v: impl IntoIterator<Item = f64>) -> Self {
        if let Some(c) = cats {
            return Self::Band(c.clone());
        }
        let (lo, hi) = extent(v).unwrap_or((0.0, 1.0));
        if kind == Kind::Time {
            return if hi > lo {
                Self::Time(lo, hi)
            } else {
                Self::Time(lo - 43_200.0, hi + 43_200.0)
            };
        }
        if hi > lo {
            Self::Num(lo, hi)
        } else {
            Self::Num(lo - 1.0, hi + 1.0)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Axis {
    pub dom: Dom,
    /// Pixels at the start and end.
    pub a: f64,
    pub b: f64,
}

impl Axis {
    pub fn at(&self, v: f64) -> f64 {
        let t = match &self.dom {
            Dom::Num(lo, hi) | Dom::Time(lo, hi) => (v - lo) / (hi - lo),
            Dom::Log(lo, hi) => (v.max(1e-300) / lo).ln() / (hi / lo).ln(),
            Dom::Band(n) => (v + 0.5) / n.len() as f64,
        };
        self.a + (self.b - self.a) * t
    }
    /// Pixels per category.
    pub fn band(&self) -> f64 {
        match &self.dom {
            Dom::Band(n) => (self.b - self.a).abs() / n.len().max(1) as f64,
            _ => 1.0,
        }
    }

    pub fn ticks(&self, want: f64) -> Vec<(f64, String)> {
        match &self.dom {
            Dom::Num(lo, hi) => {
                let step = nice((hi - lo) / want.max(1.0));
                number_ticks(*lo, *hi, step)
            }
            Dom::Log(lo, hi) => {
                let mut out = Vec::new();
                let mut p = 10f64.powf(lo.log10().floor());
                while p <= *hi {
                    for m in [1.0, 2.0, 5.0] {
                        let wide = (hi / lo).log10() > want / 2.0;
                        if p * m >= lo * 0.999 && p * m <= hi * 1.001 && (m == 1.0 || !wide) {
                            out.push((p * m, crate::spec::fmt(p * m)));
                        }
                    }
                    p *= 10.0;
                }
                out
            }
            Dom::Time(lo, hi) => time_ticks(*lo, *hi, want),
            Dom::Band(n) => n
                .iter()
                .enumerate()
                .map(|(i, n)| (i as f64, n.clone()))
                .collect(),
        }
    }
}

fn number_ticks(lo: f64, hi: f64, step: f64) -> Vec<(f64, String)> {
    let big = lo.abs().max(hi.abs());
    let (unit, suffix) = match big {
        _ if big >= 1e12 => (1e12, "T"),
        _ if big >= 1e9 => (1e9, "B"),
        _ if big >= 1e6 => (1e6, "M"),
        _ => (1.0, ""),
    };
    let digits = (-(step / unit).log10() + 1e-9).ceil().clamp(0.0, 10.0) as usize;
    let first = (lo / step - 1e-9).ceil() as i64;
    (first..first + 60)
        .map(|i| i as f64 * step)
        .take_while(|v| *v <= hi + step * 1e-6)
        .map(|v| (v, format!("{}{suffix}", fixed(v / unit, digits, false))))
        .collect()
}

fn time_ticks(lo: f64, hi: f64, want: f64) -> Vec<(f64, String)> {
    const DAY: f64 = 86_400.0;
    let gap = (hi - lo) / want.max(1.0);
    let mut out = Vec::new();
    if gap < DAY {
        let steps = [
            1.0, 5.0, 15.0, 60.0, 300.0, 900.0, 1800.0, 3600.0, 7200.0, 14_400.0, 21_600.0,
            43_200.0, DAY,
        ];
        let step = steps.into_iter().find(|s| *s >= gap).unwrap_or(DAY);
        let mut t = (lo / step).ceil() * step;
        while t <= hi {
            let s = t.rem_euclid(DAY) as u32;
            let (_, m, d) = civil(t);
            out.push((
                t,
                match s {
                    0 => format!("{d} {}", month_name(m)),
                    _ if step < 60.0 => format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
                    _ => format!("{:02}:{:02}", s / 3600, s / 60 % 60),
                },
            ));
            t += step;
        }
    } else if gap < 20.0 * DAY {
        let step = [1.0, 2.0, 5.0, 7.0, 14.0, 21.0]
            .into_iter()
            .find(|s| s * DAY >= gap)
            .unwrap_or(21.0)
            * DAY;
        let mut t = (lo / step).ceil() * step;
        while t <= hi {
            let (_, m, d) = civil(t);
            out.push((t, format!("{d} {}", month_name(m))));
            t += step;
        }
    } else {
        let months = gap / (30.44 * DAY);
        let step = [1, 2, 3, 6, 12, 24, 60, 120, 240, 600]
            .into_iter()
            .find(|s| *s as f64 >= months)
            .unwrap_or(1200);
        let (y, m, _) = civil(lo);
        let mut k = (y * 12 + m as i32 - 1).div_euclid(step) * step;
        loop {
            let (y, m) = (k.div_euclid(12), k.rem_euclid(12) as u32 + 1);
            let t = days_from_civil(y, m, 1) as f64 * DAY;
            if t > hi {
                break;
            }
            if t >= lo {
                out.push((
                    t,
                    if step >= 12 || m == 1 {
                        y.to_string()
                    } else {
                        format!("{} {:02}", month_name(m), y.rem_euclid(100))
                    },
                ));
            }
            k += step;
        }
    }
    out
}

pub struct Frame {
    pub area: Area,
    pub x: Axis,
    pub y: Axis,
}

impl Frame {
    pub fn at(&self, x: f64, y: f64) -> Point {
        (self.x.at(x), self.y.at(y))
    }
}

/// Lay out and draw both axes in `room`. Categories on `y` run from the top.
pub fn frame(sc: &mut Scene, s: &Spec, room: Area, x: Dom, y: Dom) -> Frame {
    let th = sc.theme.clone();
    let title = |k: &str| s.str(k).map(String::from);
    let (xt, yt) = (title("xTitle"), title("yTitle"));
    let mut a = Area {
        t: room.t + if yt.is_some() { 18.0 } else { 4.0 },
        b: room.b - if xt.is_some() { 38.0 } else { 20.0 },
        ..room
    };
    let rows = matches!(y, Dom::Band(_));
    let ya = if rows {
        Axis {
            dom: y,
            a: a.t,
            b: a.b,
        }
    } else {
        Axis {
            dom: y,
            a: a.b,
            b: a.t,
        }
    };
    let yt_list = ya.ticks((a.h() / 45.0).clamp(2.0, 10.0));
    let widest = yt_list
        .iter()
        .map(|t| text_width(&t.1, 11.0))
        .fold(0.0, f64::max);
    let left = widest.min(a.w() * 0.3);
    a.l += left + 8.0;
    a.r -= 6.0;
    let xa = Axis {
        dom: x,
        a: a.l,
        b: a.r,
    };
    let every = |band: f64, size: f64| (size / band.max(0.1)).ceil().max(1.0) as usize;
    let skip = if rows { every(ya.band(), 13.0) } else { 1 };
    for (i, (v, t)) in yt_list.iter().enumerate() {
        let py = ya.at(*v);
        if !rows {
            sc.line(&[(a.l, py), (a.r, py)], th.grid, 1.0);
        }
        if i % skip == 0 {
            sc.text(
                (a.l - 7.0, py),
                fit(t, 11.0, left),
                11.0,
                Align::Right,
                th.muted,
            );
        }
    }
    let columns = matches!(xa.dom, Dom::Band(_));
    let xt_list = xa.ticks((a.w() / 85.0).clamp(2.0, 12.0));
    let longest = xt_list
        .iter()
        .map(|t| text_width(&t.1, 11.0))
        .fold(0.0, f64::max);
    // Long category names are cut to about nine letters before any is left out.
    let skip = if columns {
        every(xa.band(), longest.min(62.0) + 6.0)
    } else {
        1
    };
    for (i, (v, t)) in xt_list.iter().enumerate() {
        let px = xa.at(*v);
        if !columns {
            sc.line(&[(px, a.t), (px, a.b)], th.grid, 1.0);
        }
        if i % skip == 0 {
            let t = if columns {
                fit(t, 11.0, xa.band() * skip as f64 - 4.0)
            } else {
                t.clone()
            };
            let half = text_width(&t, 11.0) / 2.0;
            let px = px.clamp(half + 2.0, (sc.width - half - 2.0).max(half + 2.0));
            sc.text((px, a.b + 11.0), t, 11.0, Align::Center, th.muted);
        }
    }
    if let Some(t) = yt {
        sc.text((room.l, room.t + 6.0), t, 11.0, Align::Left, th.muted);
    }
    if let Some(t) = xt {
        sc.text((a.mid().0, room.b - 7.0), t, 11.0, Align::Center, th.muted);
    }
    Frame {
        area: a,
        x: xa,
        y: ya,
    }
}

/// A key for a colour scale, along the top right of `room`.
pub fn scale_key(
    sc: &mut Scene,
    room: Area,
    lo: &str,
    hi: &str,
    color: impl Fn(f64) -> Color,
) -> Area {
    let th = sc.theme.clone();
    let y = room.t + 6.0;
    let right = room.r - text_width(hi, 11.0) - 6.0;
    let left = right - 90.0;
    for i in 0..18 {
        let x = left + i as f64 * 5.0;
        sc.rect(
            (x, y - 4.0),
            (x + 5.0, y + 4.0),
            color(i as f64 / 17.0),
            None,
        );
    }
    sc.text((room.r, y), hi, 11.0, Align::Right, th.muted);
    sc.text((left - 6.0, y), lo, 11.0, Align::Right, th.muted);
    Area {
        t: room.t + 18.0,
        ..room
    }
}
