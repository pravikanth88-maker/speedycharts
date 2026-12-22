//! The chart types of `speedycharts-plot`: list them, draw one to a PNG or SVG, or hand it
//! to the open app.

use crate::data::parse_time;
use crate::snapshot;
use crate::tools::{Reply, Tools, n, s};
use base64::Engine;
use serde_json::{Map, Value, json};
use speedycharts_plot::{Align, Mark, Scene, TYPES, draw, find};
use std::time::Duration;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, StrokeDash, Transform};

/// Arguments about where the data comes from; all others describe the chart.
const OURS: &[&str] = &[
    "symbols",
    "timeframe",
    "store_source",
    "from",
    "to",
    "last",
    "format",
];

const MOST_SYMBOLS: usize = 60;

pub fn definitions() -> Vec<Value> {
    let ro = json!({ "readOnlyHint": true, "openWorldHint": false });
    let live = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    let part = |d: &str| json!({ "type": "string", "description": d });
    let mut props = json!({
        "type": part("Chart type id from list_chart_types, e.g. bar, treemap, sankey, box, renko, efficient_frontier"),
        "data": { "description": "Rows as objects [{\"month\":\"Jan\",\"sales\":12}], or {\"columns\":[…],\"rows\":[[…]]}, or a list per column. Dates as YYYY-MM-DD or Unix seconds. Leave out when giving symbols." },
        "symbols": { "type": "array", "items": { "type": "string" }, "maxItems": MOST_SYMBOLS, "description": "Take the data from the local store instead: price bars of these symbols, as columns time, symbol, open, high, low, close, volume" },
        "timeframe": part("With symbols: 1m, 5m, 15m, 1h, 1d, 1w, 1M. Default: daily if stored"),
        "store_source": part("With symbols: the data source, when a symbol is stored from more than one"),
        "from": part("With symbols: first date, YYYY-MM-DD"),
        "to": part("With symbols: last date, YYYY-MM-DD (inclusive)"),
        "last": { "type": "integer", "minimum": 2, "maximum": 20000, "default": 260, "description": "With symbols: bars per symbol (the latest of the range)" },
        "title": part("Title"),
        "subtitle": part("Smaller line under the title"),
        "x": part("Column along x, or the categories"),
        "y": { "type": ["string", "array"], "items": { "type": "string" }, "description": "Column or columns of values" },
        "series": part("Column that splits rows into series or groups"),
        "value": { "type": ["string", "number"], "description": "Column of amounts (for gauge and liquid: the number itself)" },
        "label": part("Column of names"),
        "size": part("Column of dot sizes"),
        "source": part("Column with where a link starts"),
        "target": part("Column with where a link ends"),
        "parent": part("Column naming each row's parent"),
        "levels": { "type": ["array", "integer"], "items": { "type": "string" }, "description": "Columns from outer to inner for hierarchies; for contour: how many lines" },
        "colors": { "type": "array", "items": { "type": "string" }, "description": "#rrggbb for each series in turn" },
        "xTitle": part("Name of the x axis"),
        "yTitle": part("Name of the y axis"),
        "theme": { "type": "string", "enum": ["dark", "light"], "default": "dark" },
        "width": { "type": "integer", "minimum": 200, "maximum": 1600, "default": 900 },
        "height": { "type": "integer", "minimum": 160, "maximum": 1600, "default": 540 }
    });
    let show = json!({ "type": "object", "properties": props.clone(), "required": ["type"], "additionalProperties": true });
    props["format"] = json!({ "type": "string", "enum": ["png", "svg"], "default": "png", "description": "png returns an image to look at; svg returns the document's text" });
    vec![
        json!({
            "name": "list_chart_types",
            "title": "List chart types",
            "description": format!("The {} chart types `chart` can draw: business, statistical, hierarchy, flow, 3D, map and price charts, with the columns and options each reads. Give a type for its details and a working example.", TYPES.len()),
            "inputSchema": { "type": "object", "properties": {
                "type": { "type": "string", "description": "One type, for details and an example" },
                "query": { "type": "string", "description": "Only types whose name, group or description contains this" }
            } },
            "annotations": ro
        }),
        json!({
            "name": "chart",
            "title": "Draw any chart",
            "description": "Draw a chart of any type in list_chart_types from data you give, or from stored symbols, and return it as an image. Columns are guessed when not named. A type's own options (such as horizontal, bins, box, window, rotate) go beside the others. For a price chart with indicators and levels, use snapshot. Needs no app running.",
            "inputSchema": { "type": "object", "properties": props, "required": ["type"], "additionalProperties": true },
            "annotations": ro
        }),
        json!({
            "name": "show_chart",
            "title": "Show a chart in the app",
            "description": "Open a chart of any type in the Charts window of the user's open SpeedyCharts app, where they can point at values, change it and export it. Same arguments as chart.",
            "inputSchema": show,
            "annotations": live
        }),
    ]
}

/// The types as text, or one type with its example.
pub fn list(a: &Value) -> Result<Reply, String> {
    if let Some(name) = s(a, "type") {
        let t = find(name).ok_or_else(|| unknown(name))?;
        let mut example = t.example();
        if t.from_bars() {
            // Real use names symbols; a year of made-up prices would only be noise.
            let o = example.as_object_mut().ok_or("no example")?;
            o.remove("data");
            o.insert("symbols".into(), json!(["RELIANCE", "TCS"]));
        }
        let text = format!(
            "{} ({}), {}\n{}\nReads: {}\nExample arguments for chart:\n{}",
            t.id,
            t.name,
            t.group,
            t.about,
            t.needs,
            serde_json::to_string(&example).unwrap_or_default()
        );
        return Ok(Reply::text(text));
    }
    let q = s(a, "query").unwrap_or("").to_lowercase();
    let hit = |t: &&speedycharts_plot::Type| {
        q.is_empty()
            || [t.id, t.name, t.group, t.about]
                .iter()
                .chain(t.also)
                .any(|x| x.to_lowercase().contains(&q))
    };
    let mut out = String::new();
    let mut group = "";
    for t in TYPES.iter().filter(hit) {
        if t.group != group {
            group = t.group;
            out += &format!("\n{group}\n");
        }
        out += &format!("- {}: {} Reads: {}\n", t.id, t.about, t.needs);
    }
    if out.is_empty() {
        return Err(format!("no chart type matches '{q}'"));
    }
    Ok(Reply::text(out.trim_start()))
}

fn unknown(name: &str) -> String {
    let want = name.to_lowercase();
    let near: Vec<&str> = TYPES
        .iter()
        .filter(|t| {
            want.split([' ', '_', '-'])
                .any(|w| w.len() > 2 && t.id.contains(w))
        })
        .map(|t| t.id)
        .take(6)
        .collect();
    let hint = if near.is_empty() {
        "see list_chart_types".to_string()
    } else {
        format!("did you mean {}?", near.join(", "))
    };
    format!("there is no chart type '{name}'; {hint}")
}

impl Tools {
    /// The chart's description with its data in place, and what to say about that data.
    fn describe(&self, a: &Value) -> Result<(Value, Vec<String>), String> {
        let name = s(a, "type").ok_or("type is required (see list_chart_types)")?;
        let t = find(name).ok_or_else(|| unknown(name))?;
        let mut o: Map<String, Value> = a.as_object().cloned().unwrap_or_default();
        OURS.iter().for_each(|k| drop(o.remove(*k)));
        o.insert("type".into(), json!(t.id));
        let symbols: Vec<&str> = match a.get("symbols") {
            Some(Value::String(one)) => vec![one],
            Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        // Some clients send nested values as JSON text.
        for k in ["data", "geo"] {
            if let Some(v) = o
                .get(k)
                .and_then(Value::as_str)
                .and_then(|t| serde_json::from_str(t).ok())
            {
                o.insert(k.into(), v);
            }
        }
        let mut notes = Vec::new();
        if symbols.is_empty() {
            if !o.contains_key("data") {
                return Err(if t.from_bars() {
                    "give symbols (from list_series) or data".into()
                } else {
                    "data is required".into()
                });
            }
        } else {
            let (data, said) = self.price_rows(&symbols, a)?;
            o.insert("data".into(), data);
            notes = said;
        }
        Ok((Value::Object(o), notes))
    }

    /// Bars of the symbols as columns, with times as the exchange's clock shows them.
    fn price_rows(&self, symbols: &[&str], a: &Value) -> Result<(Value, Vec<String>), String> {
        if symbols.len() > MOST_SYMBOLS {
            return Err(format!("at most {MOST_SYMBOLS} symbols at once"));
        }
        let mut col: [Vec<Value>; 7] = Default::default();
        let mut notes = Vec::new();
        for sym in symbols {
            let ser = self
                .store
                .load(sym, s(a, "timeframe"), s(a, "store_source"))?;
            let time = |k: &str, end| {
                s(a, k)
                    .map(|v| parse_time(v, ser.utc_offset, end))
                    .transpose()
            };
            let (i, j) = ser.window(
                time("from", false)?,
                time("to", true)?,
                n(a, "last", 260, 20_000).max(2),
            );
            if i == j {
                return Err(format!("{} has no bars in that date range", ser.symbol));
            }
            let b = &ser.bars;
            for k in i..j {
                let row = [
                    json!(b.time[k] + ser.utc_offset),
                    json!(ser.symbol),
                    json!(b.open[k]),
                    json!(b.high[k]),
                    json!(b.low[k]),
                    json!(b.close[k]),
                    json!(b.volume[k]),
                ];
                col.iter_mut().zip(row).for_each(|(c, v)| c.push(v));
            }
            let mut said = format!(
                "{} {}: {} bars, {} to {}",
                ser.symbol,
                ser.timeframe,
                j - i,
                ser.fmt_time(b.time[i]),
                ser.fmt_time(b.time[j - 1])
            );
            let jump = |k: &usize| {
                let r = b.close[*k] / b.close[*k - 1];
                !ser.intraday() && !(0.62..1.7).contains(&r)
            };
            if let Some(k) = (i + 1..j).find(jump) {
                said += &format!(
                    " (its price jumps on {}: perhaps a split the data does not adjust for)",
                    ser.fmt_time(b.time[k])
                );
            }
            notes.push(said);
        }
        let names = ["time", "symbol", "open", "high", "low", "close", "volume"];
        let data: Map<String, Value> = names
            .into_iter()
            .zip(col)
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect();
        Ok((Value::Object(data), notes))
    }

    pub fn chart(&self, a: &Value) -> Result<Reply, String> {
        let (mut spec, mut notes) = self.describe(a)?;
        for (k, d) in [("width", 900), ("height", 540)] {
            spec[k] = json!(n(a, k, d, 1600));
        }
        let sc = draw(&spec)?;
        notes.extend(sc.notes.iter().cloned());
        let kind = find(spec["type"].as_str().unwrap_or("")).map_or("Chart", |t| t.name);
        let text = [format!("{kind} chart.")]
            .into_iter()
            .chain(notes)
            .collect::<Vec<_>>()
            .join("\n");
        let picture = if s(a, "format") == Some("svg") {
            json!({ "type": "text", "text": sc.svg() })
        } else {
            let png = base64::engine::general_purpose::STANDARD.encode(png(&sc)?);
            json!({ "type": "image", "data": png, "mimeType": "image/png" })
        };
        Ok(Reply {
            content: vec![picture, json!({ "type": "text", "text": text })],
            structured: None,
        })
    }

    pub fn show_chart(&self, a: &Value) -> Result<Reply, String> {
        let (spec, _) = self.describe(a)?;
        // Say what is wrong here rather than in the user's window.
        draw(&spec)?;
        let r = self.bridge.call(
            "show_chart",
            json!({ "chart": spec }),
            Duration::from_secs(20),
        )?;
        Ok(Reply::text(
            r.get("message").and_then(Value::as_str).unwrap_or("Shown."),
        ))
    }
}

/// Twice the size, for sharp lines and readable small text.
const K: f32 = 2.0;

pub fn png(sc: &Scene) -> Result<Vec<u8>, String> {
    let mut px = Pixmap::new((sc.width as f32 * K) as u32, (sc.height as f32 * K) as u32)
        .ok_or("bad image size")?;
    let ink = |c: speedycharts_plot::Color| Color::from_rgba8(c.0, c.1, c.2, c.3);
    let paint = |c: speedycharts_plot::Color| {
        let mut p = Paint::default();
        p.set_color(ink(c));
        p.anti_alias = true;
        p
    };
    px.fill(ink(sc.theme.bg));
    let big = Transform::from_scale(K, K);
    for m in &sc.marks {
        match m {
            Mark::Path {
                rings,
                closed,
                fill,
                stroke,
                width,
                dash,
                ..
            } => {
                let mut b = PathBuilder::new();
                for r in rings {
                    let mut p = r.iter();
                    if let Some([x, y]) = p.next() {
                        b.move_to(*x, *y);
                    }
                    p.for_each(|[x, y]| b.line_to(*x, *y));
                    if *closed {
                        b.close();
                    }
                }
                let Some(path) = b.finish() else { continue };
                if let Some(c) = fill {
                    px.fill_path(&path, &paint(*c), FillRule::EvenOdd, big, None);
                }
                if let Some(c) = stroke {
                    let dash = if *dash {
                        StrokeDash::new(vec![4.0, 4.0], 0.0)
                    } else {
                        None
                    };
                    px.stroke_path(
                        &path,
                        &paint(*c),
                        &Stroke {
                            width: *width,
                            dash,
                            ..Stroke::default()
                        },
                        big,
                        None,
                    );
                }
            }
            Mark::Circle { x, y, r, fill, .. } => {
                if let Some(path) = PathBuilder::from_circle(*x, *y, r.max(0.3)) {
                    px.fill_path(&path, &paint(*fill), FillRule::Winding, big, None);
                }
            }
            Mark::Text {
                x,
                y,
                text,
                size,
                align,
                color,
                ..
            } => {
                let plain: String = text
                    .chars()
                    .map(|c| match c {
                        '…' => '.',
                        '→' | '›' => '-',
                        '×' => 'x',
                        c => c,
                    })
                    .collect();
                let scale = (size * K / 10.0).round().max(1.0);
                let w = snapshot::text_w(&plain, scale) - scale;
                let left = match align {
                    Align::Left => 0.0,
                    Align::Center => w / 2.0,
                    Align::Right => w,
                };
                snapshot::text(
                    &mut px,
                    &plain,
                    x * K - left,
                    y * K - 3.5 * scale,
                    ink(*color),
                    scale,
                );
            }
        }
    }
    px.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use crate::bridge::Bridge;
    use crate::data::tests::sample_store;
    use crate::tools::Tools;
    use base64::Engine;
    use serde_json::{Value, json};

    fn tools() -> (tempfile::TempDir, Tools) {
        let (d, store) = sample_store();
        (
            d,
            Tools {
                store,
                bridge: Bridge::default(),
            },
        )
    }

    /// How much of the picture is not background.
    fn drawn(v: &Value) -> (u32, u32, f64) {
        let png = base64::engine::general_purpose::STANDARD
            .decode(v["data"].as_str().unwrap())
            .unwrap();
        let p = tiny_skia::Pixmap::decode_png(&png).unwrap();
        let bg = p.pixels()[0];
        let n = p.pixels().iter().filter(|x| **x != bg).count();
        (p.width(), p.height(), n as f64 / p.pixels().len() as f64)
    }

    #[test]
    fn given_data_becomes_a_picture() {
        let (_d, t) = tools();
        let data = json!([{ "city": "Delhi", "rain": 8 }, { "city": "Mumbai", "rain": 22 }]);
        let r = t
            .call(
                "chart",
                &json!({ "type": "bar chart", "data": data, "width": 400, "height": 300 }),
            )
            .unwrap();
        let (w, h, part) = drawn(&r.content[0]);
        assert_eq!((w, h), (800, 600));
        assert!(part > 0.2, "{part}");
        // As text, for clients that send nested values so.
        let r = t
            .call(
                "chart",
                &json!({ "type": "pie", "data": data.to_string(), "format": "svg" }),
            )
            .unwrap();
        assert!(
            r.content[0]["text"]
                .as_str()
                .unwrap()
                .contains("Mumbai: 22")
        );
    }

    #[test]
    fn stored_symbols_can_be_the_data() {
        let (_d, t) = tools();
        for id in [
            "renko",
            "drawdown",
            "seasonality",
            "monte_carlo",
            "candlestick",
        ] {
            let r = t
                .call(
                    "chart",
                    &json!({ "type": id, "symbols": ["reliance"], "last": 200 }),
                )
                .unwrap();
            assert!(drawn(&r.content[0]).2 > 0.005, "{id}");
            assert!(
                r.content[1]["text"]
                    .as_str()
                    .unwrap()
                    .contains("RELIANCE 1d: 200 bars"),
                "{id}"
            );
        }
        assert!(
            t.call(
                "chart",
                &json!({ "type": "ratio", "symbols": ["RELIANCE"] })
            )
            .unwrap_err()
            .contains("2 symbols")
        );
        assert!(
            t.call("chart", &json!({ "type": "renko" }))
                .unwrap_err()
                .contains("symbols")
        );
        assert!(
            t.call("chart", &json!({ "type": "bars stacked" }))
                .unwrap_err()
                .contains("stacked_bar")
        );
    }

    #[test]
    fn types_are_listed_and_every_example_works_as_given() {
        let (_d, t) = tools();
        let all = t.call("list_chart_types", &json!({})).unwrap();
        let all = all.content[0]["text"].as_str().unwrap();
        for ty in speedycharts_plot::TYPES {
            assert!(all.contains(&format!("- {}:", ty.id)));
            let one = t
                .call("list_chart_types", &json!({ "type": ty.id }))
                .unwrap();
            let text = one.content[0]["text"].as_str().unwrap();
            let mut example: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
            // Small pictures: painting is slow without optimisation.
            example["width"] = json!(300);
            example["height"] = json!(200);
            if ty.from_bars() {
                assert!(example["symbols"].is_array());
            } else {
                t.call("chart", &example)
                    .unwrap_or_else(|e| panic!("{}: {e}", ty.id));
            }
        }
        let some = t
            .call("list_chart_types", &json!({ "query": "hierarch" }))
            .unwrap();
        assert!(
            some.content[0]["text"]
                .as_str()
                .unwrap()
                .contains("treemap")
        );
    }

    #[test]
    fn a_wrong_chart_is_refused_before_reaching_the_app() {
        let (_d, t) = tools();
        let bad = json!({ "type": "line", "y": "price", "data": [{ "a": 1 }] });
        assert!(t.call("show_chart", &bad).unwrap_err().contains("price"));
        let good = json!({ "type": "pie", "data": [{ "a": "x", "b": 1 }] });
        assert!(
            t.call("show_chart", &good)
                .unwrap_err()
                .contains("not connected")
        );
    }
}
