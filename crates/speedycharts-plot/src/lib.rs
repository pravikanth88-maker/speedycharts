//! Every chart that is not price over time on the live canvas: about ninety types drawn
//! from one small JSON description.
//!
//! ```
//! let scene = speedycharts_plot::draw(&serde_json::json!({
//!     "type": "bar",
//!     "data": [{ "fruit": "Apples", "sold": 12 }, { "fruit": "Pears", "sold": 7 }]
//! })).unwrap();
//! assert!(scene.svg().starts_with("<svg"));
//! ```
//!
//! A [`Scene`] is a flat list of shapes, so the browser, the MCP server's PNG and the SVG
//! export all show the same picture. The live chart's engine stays separate: it is built
//! for streaming and millions of bars, this for summaries of up to 200,000 rows.

// Rows, columns and names live side by side in parallel lists.
#![allow(clippy::needless_range_loop)]

mod axes;
mod business;
pub mod decimate;
mod examples;
pub mod finance;
mod flow;
mod radial;
pub mod scene;
mod space;
pub mod spec;
pub mod stats;
mod tree;

pub use scene::{
    Align, Color, CrosshairPoint, CrosshairSeries, HitInfo, Mark, PlotMeta, Scene, SeriesMeta,
    Theme,
};
use serde_json::{Value, json};
use spec::{Res, Spec, Table};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

fn geo_cache() -> &'static Mutex<HashMap<String, Arc<Value>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Value>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Register a GeoJSON FeatureCollection or TopoJSON Topology under `name` for reuse via `"geoRef"`.
pub fn register_geo(name: impl Into<String>, value: Value) {
    if let Ok(mut map) = geo_cache().lock() {
        map.insert(name.into(), Arc::new(value));
    }
}

/// Fetch a previously registered map geometry.
pub fn get_geo(name: &str) -> Option<Arc<Value>> {
    geo_cache().lock().ok()?.get(name).cloned()
}

/// Remove a registered map geometry.
pub fn unregister_geo(name: &str) -> bool {
    geo_cache()
        .lock()
        .ok()
        .and_then(|mut m| m.remove(name))
        .is_some()
}

/// List all registered map geometry names.
pub fn list_geo() -> Vec<String> {
    geo_cache()
        .lock()
        .ok()
        .map(|m| {
            let mut keys: Vec<String> = m.keys().cloned().collect();
            keys.sort();
            keys
        })
        .unwrap_or_default()
}

pub struct Type {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub about: &'static str,
    /// The columns it reads, and its own options.
    pub needs: &'static str,
    /// Other names people use for it.
    pub also: &'static [&'static str],
    example: fn() -> Value,
    draw: fn(&Spec, &mut Scene) -> Res<()>,
}

impl Type {
    /// A description that draws this chart from made-up data.
    pub fn example(&self) -> Value {
        let mut v = (self.example)();
        v["type"] = json!(self.id);
        if v.get("title").is_none() {
            v["title"] = json!(self.name);
        }
        v
    }
    /// Made from price bars, so symbols can stand in for data.
    pub fn from_bars(&self) -> bool {
        self.group == "Price"
    }
}

pub use examples::TYPES;

fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

pub fn find(name: &str) -> Option<&'static Type> {
    let n = plain(name);
    let short = n
        .strip_suffix("chart")
        .or(n.strip_suffix("plot"))
        .or(n.strip_suffix("diagram"))
        .unwrap_or(&n);
    [n.as_str(), short].into_iter().find_map(|n| {
        TYPES.iter().find(|t| {
            plain(t.id) == n || plain(t.name) == n || t.also.iter().any(|a| plain(a) == n)
        })
    })
}

/// Draw a description. The error says what to change.
pub fn draw(v: &Value) -> Res<Scene> {
    let mut o = v
        .as_object()
        .ok_or("a chart is described by a JSON object")?
        .clone();
    let name = o
        .get("type")
        .and_then(Value::as_str)
        .ok_or("say which \"type\" of chart to draw")?;
    let t = find(name).ok_or_else(|| format!("there is no chart type \"{name}\""))?;
    let data = o
        .remove("data")
        .ok_or("the chart needs \"data\": a list of rows")?;
    let side = |k: &str, d: f64| {
        o.get(k)
            .and_then(Value::as_f64)
            .unwrap_or(d)
            .clamp(160.0, 4000.0)
            .round()
    };
    let theme =
        Theme::named(o.get("theme").and_then(Value::as_str).unwrap_or("dark")).with_overrides(&o);
    let mut sc = Scene::new(side("width", 900.0), side("height", 540.0), theme.clone());
    let s = Spec {
        t: Table::parse(&data)?,
        o,
        theme,
    };
    (t.draw)(&s, &mut sc)?;
    Ok(sc)
}

/// All types with their examples, for a gallery.
pub fn catalog() -> Value {
    let one = |t: &Type| {
        json!({
            "id": t.id, "name": t.name, "group": t.group, "about": t.about, "needs": t.needs,
            "fromBars": t.from_bars(), "example": t.example(),
        })
    };
    TYPES.iter().map(one).collect()
}
