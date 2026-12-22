//! The description of a chart: its type, its rows, and which column plays which part.

use crate::scene::{Color, Theme};
use serde_json::{Map, Value};
use speedycharts_model::time::{civil_from_days, days_from_civil};

pub type Res<T> = Result<T, String>;

const MAX_ROWS: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number,
    /// UTC seconds.
    Time,
    Text,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub names: Vec<String>,
    cols: Vec<Vec<Value>>,
    pub rows: usize,
}

/// "2026-12-22", "2026-12", "2026-12-22 09:15" or "2026-12-22T09:15:00Z", as UTC seconds.
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('Z');
    let (date, clock) = s.split_once([' ', 'T']).unwrap_or((s, ""));
    let d: Vec<&str> = date.split('-').collect();
    if !(2..=3).contains(&d.len()) || d[0].len() != 4 || d[1..].iter().any(|p| p.len() != 2) {
        return None;
    }
    let part = |i: usize| d.get(i).map_or(Some(1), |p| p.parse::<u32>().ok());
    let (y, m, day) = (d[0].parse::<i32>().ok()?, part(1)?, part(2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    let mut secs = 0.0;
    if !clock.is_empty() {
        for (p, unit) in clock.split(':').zip([3600.0, 60.0, 1.0]) {
            secs += p.parse::<f64>().ok()? * unit;
        }
    }
    Some(days_from_civil(y, m, day) as f64 * 86_400.0 + secs)
}

fn as_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s
            .trim()
            .replace(',', "")
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite()),
        Value::Bool(b) => Some(*b as u8 as f64),
        _ => None,
    }
}

impl Table {
    /// Rows as objects, columns as arrays, or `{ "columns": [...], "rows": [[...]] }`.
    pub fn parse(v: &Value) -> Res<Self> {
        let mut t = Self::default();
        match v {
            Value::Array(rows) => {
                for (i, r) in rows.iter().enumerate() {
                    let r = r
                        .as_object()
                        .ok_or("each row of data must be an object, like {\"x\": 1}")?;
                    for (k, v) in r {
                        let c = t.names.iter().position(|n| n == k).unwrap_or_else(|| {
                            t.names.push(k.clone());
                            t.cols.push(vec![Value::Null; i]);
                            t.cols.len() - 1
                        });
                        t.cols[c].push(v.clone());
                    }
                    t.cols.iter_mut().for_each(|c| c.resize(i + 1, Value::Null));
                }
                t.rows = rows.len();
            }
            Value::Object(o) if o.contains_key("rows") => {
                let names = o
                    .get("columns")
                    .and_then(Value::as_array)
                    .ok_or("data.columns must list the names")?;
                t.names = names
                    .iter()
                    .map(|n| n.as_str().unwrap_or_default().to_string())
                    .collect();
                t.cols = vec![Vec::new(); t.names.len()];
                for r in o["rows"].as_array().ok_or("data.rows must be a list")? {
                    for (c, col) in t.cols.iter_mut().enumerate() {
                        col.push(r.get(c).cloned().unwrap_or(Value::Null));
                    }
                    t.rows += 1;
                }
            }
            Value::Object(o) => {
                for (k, v) in o {
                    let c = v
                        .as_array()
                        .ok_or_else(|| format!("data.{k} must be a list"))?;
                    t.rows = t.rows.max(c.len());
                    t.names.push(k.clone());
                    t.cols.push(c.clone());
                }
                t.cols
                    .iter_mut()
                    .for_each(|c| c.resize(t.rows, Value::Null));
            }
            _ => return Err("data must be a list of rows".into()),
        }
        if t.rows == 0 || t.names.is_empty() {
            return Err("there is no data".into());
        }
        if t.rows > MAX_ROWS {
            return Err(format!(
                "{} rows are too many; the most is {MAX_ROWS}",
                t.rows
            ));
        }
        Ok(t)
    }

    fn col(&self, name: &str) -> Res<&Vec<Value>> {
        let i = self.names.iter().position(|n| n == name);
        i.map(|i| &self.cols[i]).ok_or_else(|| {
            format!(
                "there is no column \"{name}\"; the data has {}",
                self.names.join(", ")
            )
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    pub fn kind(&self, name: &str) -> Kind {
        let Ok(c) = self.col(name) else {
            return Kind::Text;
        };
        let mut given = c.iter().filter(|v| !v.is_null()).peekable();
        if given.peek().is_none() {
            return Kind::Text;
        }
        if given.clone().all(|v| as_number(v).is_some()) {
            let named = ["time", "date"].contains(&name.to_lowercase().as_str());
            return if named && given.all(|v| as_number(v).is_some_and(|v| v > 1e8)) {
                Kind::Time
            } else {
                Kind::Number
            };
        }
        if given.all(|v| v.as_str().and_then(parse_time).is_some()) {
            Kind::Time
        } else {
            Kind::Text
        }
    }

    /// A column as numbers (times as UTC seconds); NaN where there is none.
    pub fn num(&self, name: &str) -> Res<Vec<f64>> {
        let out: Vec<f64> = self
            .col(name)?
            .iter()
            .map(|v| {
                as_number(v)
                    .or_else(|| v.as_str().and_then(parse_time))
                    .unwrap_or(f64::NAN)
            })
            .collect();
        if out.iter().all(|v| v.is_nan()) {
            return Err(format!("the column \"{name}\" has no numbers"));
        }
        Ok(out)
    }

    pub fn text(&self, name: &str) -> Res<Vec<String>> {
        Ok(self
            .col(name)?
            .iter()
            .map(|v| match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                v => v.to_string(),
            })
            .collect())
    }
}

#[derive(Clone)]
pub struct Spec {
    pub t: Table,
    pub o: Map<String, Value>,
    pub theme: Theme,
}

/// Different values in the order they first appear.
pub fn unique(v: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    v.iter()
        .filter(|s| seen.insert(s.as_str()))
        .cloned()
        .collect()
}

impl Spec {
    pub fn str(&self, name: &str) -> Option<&str> {
        self.o.get(name).and_then(Value::as_str)
    }
    pub fn opt(&self, name: &str) -> Option<f64> {
        self.o.get(name).and_then(as_number)
    }
    pub fn num(&self, name: &str, default: f64) -> f64 {
        self.opt(name).unwrap_or(default)
    }
    pub fn flag(&self, name: &str) -> bool {
        self.o.get(name).and_then(Value::as_bool).unwrap_or(false)
    }
    pub fn list(&self, name: &str) -> Vec<String> {
        match self.o.get(name) {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => Vec::new(),
        }
    }
    pub fn color(&self, i: usize) -> Color {
        let given = self.list("colors");
        let own = given
            .get(i % given.len().max(1))
            .and_then(|c| Color::parse(c));
        own.unwrap_or_else(|| self.theme.series(i))
    }

    /// The column for a part: named by the description, else one called that, else the
    /// first that suits.
    pub fn field(&self, part: &str, also: &[&str], want: Option<Kind>) -> Res<String> {
        if let Some(s) = self.list(part).into_iter().next() {
            self.t.col(&s)?;
            return Ok(s);
        }
        for n in std::iter::once(&part).chain(also) {
            if let Some(n) = self.t.names.iter().find(|x| x.eq_ignore_ascii_case(n)) {
                return Ok(n.clone());
            }
        }
        let taken: Vec<String> = [
            "x", "y", "series", "size", "value", "label", "source", "target", "parent", "low",
            "high",
        ]
        .iter()
        .flat_map(|p| self.list(p))
        .collect();
        let fits = |n: &&String| {
            !taken.contains(n)
                && want.is_none_or(|k| (self.t.kind(n) == Kind::Number) == (k == Kind::Number))
        };
        self.t.names.iter().find(fits).cloned().ok_or_else(|| {
            format!(
                "say which column is \"{part}\"; the data has {}",
                self.t.names.join(", ")
            )
        })
    }

    pub fn x(&self) -> Res<String> {
        if !self.o.contains_key("x") && self.o.contains_key("label") {
            return self.field("label", &[], None);
        }
        self.field(
            "x",
            &["label", "name", "category", "time", "date"],
            Some(Kind::Text),
        )
        .or_else(|_| self.field("x", &[], None))
    }
    pub fn label(&self) -> Res<String> {
        self.field("label", &["x", "name", "category"], Some(Kind::Text))
            .or_else(|e| {
                if self.o.contains_key("x") {
                    self.x()
                } else {
                    Err(e)
                }
            })
    }
    pub fn value(&self) -> Res<String> {
        if !self.o.contains_key("value") && self.o.contains_key("y") {
            return self.field("y", &[], None);
        }
        self.field("value", &["y", "count", "weight"], Some(Kind::Number))
    }

    /// The value columns: those named by `y`, else every number column but `x`.
    pub fn ys(&self, x: &str) -> Res<Vec<String>> {
        let given = self.list("y");
        for g in &given {
            self.t.col(g)?;
        }
        if !given.is_empty() {
            return Ok(given);
        }
        if self.t.has("y") {
            return Ok(vec!["y".into()]);
        }
        let other = [self.str("series"), self.str("size"), Some(x)];
        let all: Vec<String> = self
            .t
            .names
            .iter()
            .filter(|n| !other.contains(&Some(n)) && self.t.kind(n) == Kind::Number)
            .cloned()
            .collect();
        if all.is_empty() {
            Err("there is no column of numbers to draw".into())
        } else {
            Ok(all)
        }
    }

    /// Category × series values; rows of the same category and series add up.
    pub fn matrix(&self) -> Res<Matrix> {
        let x = self.x()?;
        let cat = self.t.text(&x)?;
        let cats = unique(&cat);
        let at: std::collections::HashMap<&str, usize> = cats
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();
        let ys = self.ys(&x)?;
        let mut m = Matrix {
            names: Vec::new(),
            values: Vec::new(),
            cats: cats.clone(),
        };
        let mut add = |name: &str, c: usize, v: f64| {
            let s = m.names.iter().position(|n| n == name).unwrap_or_else(|| {
                m.names.push(name.to_string());
                m.values.push(vec![f64::NAN; cats.len()]);
                m.names.len() - 1
            });
            let cell = &mut m.values[s][c];
            if !v.is_nan() {
                *cell = if cell.is_nan() { v } else { *cell + v };
            }
        };
        if let Some(s) = self.str("series") {
            let (names, v) = (self.t.text(s)?, self.t.num(&ys[0])?);
            for i in 0..self.t.rows {
                add(&names[i], at[cat[i].as_str()], v[i]);
            }
        } else {
            for y in &ys {
                for (i, v) in self.t.num(y)?.into_iter().enumerate() {
                    add(y, at[cat[i].as_str()], v);
                }
            }
        }
        Ok(m)
    }

    /// Lines of (x, y) by series, sorted along x where that has an order.
    pub fn series(&self) -> Res<Series> {
        let x = if self.o.contains_key("x")
            || self.t.has("x")
            || self.t.has("time")
            || self.t.has("date")
        {
            self.x()?
        } else {
            self.t.names[0].clone()
        };
        let kind = self.t.kind(&x);
        let (xs, cats) = if kind == Kind::Text {
            let c = self.t.text(&x)?;
            let u = unique(&c);
            (
                c.iter()
                    .map(|c| u.iter().position(|v| v == c).unwrap_or(0) as f64)
                    .collect(),
                Some(u),
            )
        } else {
            (self.t.num(&x)?, None)
        };
        let ys = self.ys(&x)?;
        let mut lines: Vec<Line> = Vec::new();
        if let Some(s) = self.str("series") {
            let (names, v) = (self.t.text(s)?, self.t.num(&ys[0])?);
            lines = unique(&names)
                .into_iter()
                .map(|n| (n, Vec::new()))
                .collect();
            for i in 0..self.t.rows {
                if let Some(l) = lines.iter_mut().find(|l| l.0 == names[i]) {
                    l.1.push((xs[i], v[i], i));
                }
            }
        } else {
            for y in &ys {
                let v = self.t.num(y)?;
                lines.push((
                    y.clone(),
                    (0..self.t.rows).map(|i| (xs[i], v[i], i)).collect(),
                ));
            }
        }
        for l in &mut lines {
            l.1.retain(|p| p.0.is_finite());
        }
        Ok(Series {
            x,
            y: ys[0].clone(),
            kind,
            cats,
            lines,
        })
    }
}

pub struct Matrix {
    pub cats: Vec<String>,
    pub names: Vec<String>,
    /// By series, then category; NaN where there is none.
    pub values: Vec<Vec<f64>>,
}

/// Name, and points as x, y and row.
pub type Line = (String, Vec<(f64, f64, usize)>);

pub struct Series {
    pub x: String,
    pub y: String,
    pub kind: Kind,
    pub cats: Option<Vec<String>>,
    /// Name, and points as x, y and row.
    pub lines: Vec<Line>,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub fn month_name(m: u32) -> &'static str {
    MONTHS[(m as usize + 11) % 12]
}

/// Year, month and day of UTC seconds.
pub fn civil(t: f64) -> (i32, u32, u32) {
    let d = civil_from_days((t / 86_400.0).floor() as i64);
    (d.year, d.month, d.day)
}

pub fn date_text(t: f64) -> String {
    let (y, m, d) = civil(t);
    let s = t.rem_euclid(86_400.0) as u32;
    let day = format!("{d} {} {y}", month_name(m));
    if s == 0 {
        day
    } else {
        format!("{day} {:02}:{:02}", s / 3600, s / 60 % 60)
    }
}

/// A number for people: thousands separated, no more digits than it needs.
pub fn fmt(v: f64) -> String {
    if !v.is_finite() {
        return "none".into();
    }
    let a = v.abs();
    let digits = match a {
        _ if a >= 1000.0 || a == 0.0 => 0,
        _ if a >= 10.0 => 2,
        _ if a >= 1.0 => 3,
        _ => (2.0 - a.log10().floor()).clamp(0.0, 10.0) as usize,
    };
    fixed(v, digits, true)
}

/// `v` with that many decimals, thousands separated; `trim` drops zeros at the end.
pub fn fixed(v: f64, digits: usize, trim: bool) -> String {
    let mut s = format!("{:.digits$}", v.abs());
    if trim && s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    let (whole, rest) = s.split_at(s.find('.').unwrap_or(s.len()));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let zero = !s.contains(|c: char| c.is_ascii_digit() && c != '0');
    format!("{}{out}{rest}", if v < 0.0 && !zero { "-" } else { "" })
}
