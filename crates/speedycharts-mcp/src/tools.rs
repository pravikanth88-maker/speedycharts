//! The tools this server offers: what each takes (JSON Schema) and what it does.
//!
//! Offline tools read the local store and need nothing running. Live tools drive an open
//! SpeedyCharts app through the [`Bridge`]. All of them are view-only: SpeedyCharts has
//! no trading, and nothing here can place or change an order anywhere.

use crate::bridge::Bridge;
use crate::data::{Series, Store, parse_time};
use crate::snapshot::{self, Level, Line, Pane, Spec};
use base64::Engine;
use serde_json::{Value, json};
use speedycharts_draw::model::Kind;
use speedycharts_draw::registry::{self, Placement};
use speedycharts_ta::{Plot, batch, catalog, create, def, formula, patterns};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// A tool's answer: content blocks (text and images) and optional structured data.
#[derive(Debug)]
pub struct Reply {
    pub content: Vec<Value>,
    pub structured: Option<Value>,
}

impl Reply {
    pub fn text(t: impl Into<String>) -> Self {
        Reply {
            content: vec![json!({ "type": "text", "text": t.into() })],
            structured: None,
        }
    }
    fn data(t: impl Into<String>, v: Value) -> Self {
        Reply {
            content: vec![json!({ "type": "text", "text": t.into() })],
            structured: Some(v),
        }
    }
}

pub struct Tools {
    pub store: Store,
    pub bridge: Bridge,
}

const SERIES_ARGS: &str = r#"
  "symbol": { "type": "string", "description": "Instrument as stored, e.g. RELIANCE, NIFTY 50 (case does not matter)" },
  "timeframe": { "type": "string", "description": "Bar interval: 1m, 5m, 15m, 1h, 1d, 1w, 1M. Default: daily if stored. Longer intervals are built from shorter stored bars." },
  "source": { "type": "string", "description": "Data source (e.g. kite) when a symbol is stored from more than one" },
  "from": { "type": "string", "description": "First date, YYYY-MM-DD (exchange time) or Unix seconds" },
  "to": { "type": "string", "description": "Last date, YYYY-MM-DD (inclusive) or Unix seconds" }"#;

const TIME_DESC: &str = "Bar time: YYYY-MM-DD, \"YYYY-MM-DD HH:MM\" (exchange time) or Unix seconds; omit for the latest bar";

/// Tool definitions for `tools/list`.
pub fn definitions() -> Value {
    let mut all = own_definitions();
    if let Some(list) = all.as_array_mut() {
        list.extend(crate::plots::definitions());
    }
    all
}

fn own_definitions() -> Value {
    let series = |extra: &str, required: &[&str]| -> Value {
        let props = format!(
            "{{{SERIES_ARGS}{}{extra}}}",
            if extra.is_empty() { "" } else { "," }
        );
        json!({ "type": "object", "properties": serde_json::from_str::<Value>(&props).unwrap(), "required": required })
    };
    let ro = json!({ "readOnlyHint": true, "openWorldHint": false });
    let live = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    let point = json!({
        "type": "object",
        "properties": { "time": { "type": ["string", "number"], "description": TIME_DESC }, "price": { "type": "number" } },
        "required": ["price"]
    });
    json!([
        {
            "name": "list_series",
            "title": "List stored series",
            "description": "Every series in the local SpeedyCharts store: symbol, source, exchange, timeframe, bar count and date range.",
            "inputSchema": { "type": "object", "properties": { "query": { "type": "string", "description": "Only symbols containing this text" } } },
            "annotations": ro
        },
        {
            "name": "get_bars",
            "title": "Get bars",
            "description": "OHLCV bars of a stored series with a summary (last close, change, range high/low, average volume). Returns the last `limit` bars of the range.",
            "inputSchema": series(r#""limit": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 60, "description": "Bars to return (the latest of the range)" }"#, &["symbol"]),
            "annotations": ro
        },
        {
            "name": "list_indicators",
            "title": "List indicators",
            "description": "The built-in indicators by group: id, parameters with defaults and ranges, outputs, and whether each is drawn over price or in its own pane. Candlestick patterns are not here: see find_patterns.",
            "inputSchema": { "type": "object", "properties": { "search": { "type": "string", "description": "Only those whose id, name or group contains this" } } },
            "annotations": ro
        },
        {
            "name": "indicator",
            "title": "Compute an indicator",
            "description": "Compute an indicator over a stored series (the same Rust code the chart uses) and return its latest values with their dates.",
            "inputSchema": series(r#""id": { "type": "string", "description": "Indicator id from list_indicators, e.g. sma, ema, rsi, macd, bollinger, atr, supertrend" },
  "params": { "type": "array", "items": { "type": "number" }, "description": "Parameters in list_indicators order; missing ones take defaults" },
  "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 30 }"#, &["symbol", "id"]),
            "annotations": ro
        },
        {
            "name": "formula",
            "title": "Compute a formula",
            "description": "Compute a formula over a stored series and return its latest values. Prices (close, high, hl2, volume), other stored symbols by name (TCS, \"NIFTY 50\", also \"NIFTY 50\".high), x[3] for three bars ago, + - * / ^ comparisons and ?:, functions (sma, ema, highest, stdev, crossover, correlation, …) and any indicator (rsi(14), macd(12, 26, 9).signal). Several lines: separate with ;. An error says what is wrong.",
            "inputSchema": series(r#""formula": { "type": "string", "description": "e.g. close / \"NIFTY 50\" or ema(9) - ema(21)" },
    "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 30 }"#, &["symbol", "formula"]),
            "annotations": ro
        },
        {
            "name": "find_patterns",
            "title": "Find candlestick patterns",
            "description": "The candlestick patterns in a stored series, newest first: 61 kinds, by TA-Lib's rules. They describe shapes of candles; they are not predictions.",
            "inputSchema": series(r#""which": { "type": "string", "enum": ["all", "bullish", "bearish"], "default": "all" },
  "everyday": { "type": "boolean", "default": false, "description": "Also shapes that every few candles have (long lines, spinning tops)" },
  "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 30, "description": "Bars to look through (the latest of the range)" }"#, &["symbol"]),
            "annotations": ro
        },
        {
            "name": "snapshot",
            "title": "Chart snapshot",
            "description": "Render a candlestick chart of a stored series as a PNG image, with volume, indicators (overlays on price, others in panes below) and horizontal price levels. Needs no app running.",
            "inputSchema": series(r##""bars": { "type": "integer", "minimum": 10, "maximum": 2000, "default": 150, "description": "Bars shown (the latest of the range)" },
  "indicators": { "type": "array", "items": { "type": "object", "properties": { "id": { "type": "string" }, "params": { "type": "array", "items": { "type": "number" } }, "color": { "type": "string", "description": "#rrggbb for single-line indicators" } }, "required": ["id"] } },
  "levels": { "type": "array", "items": { "type": "object", "properties": { "price": { "type": "number" }, "label": { "type": "string" }, "color": { "type": "string" } }, "required": ["price"] } },
  "volume": { "type": "boolean", "default": true },
  "width": { "type": "integer", "minimum": 320, "maximum": 3000, "default": 1200 },
  "height": { "type": "integer", "minimum": 200, "maximum": 2000, "default": 700 },
  "theme": { "type": "string", "enum": ["dark", "light"], "default": "dark" }"##, &["symbol"]),
            "annotations": ro
        },
        {
            "name": "list_drawing_tools",
            "title": "List drawing tools",
            "description": "Drawing tools the live `draw` tool accepts, with how many points each needs.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "app_status",
            "title": "App status",
            "description": "Whether a SpeedyCharts app is connected, and if so what its active chart shows: symbol, timeframe, indicators, drawings, visible range, last price and the symbols it can open.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "open_chart",
            "title": "Open a chart",
            "description": "Show a symbol (and optionally a timeframe) on the app's active chart.",
            "inputSchema": { "type": "object", "properties": {
                "symbol": { "type": "string" },
                "timeframe": { "type": "string", "description": "1m, 5m, 15m, 1h, 1d, 1w, 1M; omit to keep the chart's" }
            }, "required": ["symbol"] },
            "annotations": live
        },
        {
            "name": "add_indicator",
            "title": "Add an indicator",
            "description": "Add an indicator to the app's active chart.",
            "inputSchema": { "type": "object", "properties": {
                "id": { "type": "string", "description": "Indicator id from list_indicators" },
                "params": { "type": "array", "items": { "type": "number" } }
            }, "required": ["id"] },
            "annotations": live
        },
        {
            "name": "add_formula",
            "title": "Add a formula or a comparison",
            "description": "Put a formula (see the formula tool) on the app's active chart: as an indicator, as another symbol to compare with, or as the chart's main series (a ratio or spread of symbols).",
            "inputSchema": { "type": "object", "properties": {
                "formula": { "type": "string", "description": "e.g. ema(9) - ema(21), or a symbol to compare with such as \"NIFTY 50\" or BINANCE:ETHUSDT" },
                "as": { "type": "string", "enum": ["indicator", "compare", "own_scale", "chart"], "default": "indicator", "description": "compare: from the same start, in percent; own_scale: over the price on its own scale; chart: the main series" },
                "scale": { "type": "string", "enum": ["linear", "log", "percent", "indexed"], "description": "Also set the chart's price scale (linear compares prices as they are)" }
            }, "required": ["formula"] },
            "annotations": live
        },
        {
            "name": "show_patterns",
            "title": "Name candlestick patterns",
            "description": "Name the candlestick patterns on the app's charts, or stop doing so.",
            "inputSchema": { "type": "object", "properties": {
                "on": { "type": "boolean", "default": true },
                "which": { "type": "string", "enum": ["all", "bullish", "bearish"], "default": "all" },
                "everyday": { "type": "boolean", "default": false }
            } },
            "annotations": live
        },
        {
            "name": "remove_indicators",
            "title": "Remove indicators",
            "description": "Remove indicators from the app's active chart: those with the given id, or all.",
            "inputSchema": { "type": "object", "properties": { "id": { "type": "string", "description": "Indicator id; omit to remove all" } } },
            "annotations": live
        },
        {
            "name": "draw_level",
            "title": "Draw a price level",
            "description": "Draw a horizontal line at a price on the app's active chart, with an optional label.",
            "inputSchema": { "type": "object", "properties": {
                "price": { "type": "number" }, "text": { "type": "string" }, "color": { "type": "string", "description": "#rrggbb" }
            }, "required": ["price"] },
            "annotations": live
        },
        {
            "name": "draw_trendline",
            "title": "Draw a trendline",
            "description": "Draw a trendline between two points on the app's active chart.",
            "inputSchema": { "type": "object", "properties": {
                "from": point, "to": point, "text": { "type": "string" }, "color": { "type": "string" }
            }, "required": ["from", "to"] },
            "annotations": live
        },
        {
            "name": "draw",
            "title": "Draw",
            "description": "Draw any fixed-point drawing tool (see list_drawing_tools: rectangle, fib_retracement, parallel_channel, text, arrow_up, long_position, ...) on the app's active chart.",
            "inputSchema": { "type": "object", "properties": {
                "tool": { "type": "string", "description": "Tool id from list_drawing_tools" },
                "points": { "type": "array", "items": point, "description": "As many points as the tool needs" },
                "text": { "type": "string" }, "color": { "type": "string" }
            }, "required": ["tool", "points"] },
            "annotations": live
        },
        {
            "name": "list_drawings",
            "title": "List drawings",
            "description": "The drawings on the app's active chart (kind, points, text, colour), as the app stores them.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": ro
        },
        {
            "name": "clear_drawings",
            "title": "Clear drawings",
            "description": "Delete every drawing on the app's active chart. Undo in the app (Ctrl+Z) brings them back.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false }
        },
        {
            "name": "set_visible_range",
            "title": "Set the visible range",
            "description": "Scroll and zoom the app's active chart to show a time range.",
            "inputSchema": { "type": "object", "properties": {
                "from": { "type": ["string", "number"], "description": TIME_DESC },
                "to": { "type": ["string", "number"], "description": TIME_DESC }
            }, "required": ["from", "to"] },
            "annotations": live
        }
    ])
}

pub fn s<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k)
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
}

pub fn n(a: &Value, k: &str, d: u64, max: u64) -> usize {
    a.get(k).and_then(Value::as_u64).unwrap_or(d).clamp(1, max) as usize
}

fn nums(a: &Value, k: &str) -> Vec<f64> {
    a.get(k)
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default()
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        "".into()
    } else if v.abs() >= 100.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

impl Tools {
    pub fn call(&self, name: &str, a: &Value) -> Result<Reply, String> {
        match name {
            "list_series" => self.list_series(a),
            "get_bars" => self.get_bars(a),
            "list_indicators" => Ok(list_indicators(s(a, "search"))),
            "formula" => self.formula(a),
            "find_patterns" => self.find_patterns(a),
            "indicator" => self.indicator(a),
            "snapshot" => self.snapshot(a),
            "list_chart_types" => crate::plots::list(a),
            "chart" => self.chart(a),
            "show_chart" => self.show_chart(a),
            "list_drawing_tools" => Ok(list_drawing_tools()),
            "app_status" => self.app_status(),
            "open_chart" => self.live("open", json!({ "symbol": s(a, "symbol").ok_or("symbol is required")?, "timeframe": s(a, "timeframe") })),
            "add_indicator" => {
                let id = s(a, "id").ok_or("id is required")?;
                def(id).ok_or_else(|| format!("unknown indicator '{id}' (see list_indicators)"))?;
                self.live("add_indicator", json!({ "id": id, "params": nums(a, "params") }))
            }
            "add_formula" => {
                let text = s(a, "formula").ok_or("formula is required")?;
                formula::compile(text, &[], &|_| None).map_err(|e| e.to_string())?;
                self.live("add_formula", json!({ "formula": text, "as": s(a, "as"), "scale": s(a, "scale") }))
            }
            "show_patterns" => self.live("patterns", json!({ "on": a.get("on"), "which": s(a, "which"), "everyday": a.get("everyday") })),
            "remove_indicators" => self.live("remove_indicators", json!({ "id": s(a, "id") })),
            "draw_level" => {
                let price = a.get("price").and_then(Value::as_f64).ok_or("price is required")?;
                self.draw("horizontal_line", &[json!({ "price": price })], a)
            }
            "draw_trendline" => {
                let p = |k: &str| a.get(k).cloned().ok_or(format!("{k} is required"));
                self.draw("trendline", &[p("from")?, p("to")?], a)
            }
            "draw" => {
                let pts = a.get("points").and_then(Value::as_array).ok_or("points is required")?;
                self.draw(s(a, "tool").ok_or("tool is required")?, pts, a)
            }
            "list_drawings" => self.live("list_drawings", json!({})),
            "clear_drawings" => self.live("clear_drawings", json!({})),
            "set_visible_range" => {
                let t = |k: &str| a.get(k).cloned().filter(|v| !v.is_null()).ok_or(format!("{k} is required"));
                self.live("set_range", json!({ "from": t("from")?, "to": t("to")? }))
            }
            _ => Err(format!("unknown tool '{name}'")),
        }
    }

    /// The series named by the arguments, and their from/to bounds.
    fn load(&self, a: &Value) -> Result<(Series, Option<i64>, Option<i64>), String> {
        let symbol = s(a, "symbol").ok_or("symbol is required")?;
        let ser = self.store.load(symbol, s(a, "timeframe"), s(a, "source"))?;
        if ser.bars.is_empty() {
            return Err(format!("{} {} has no bars", ser.symbol, ser.timeframe));
        }
        let from = s(a, "from")
            .map(|v| parse_time(v, ser.utc_offset, false))
            .transpose()?;
        let to = s(a, "to")
            .map(|v| parse_time(v, ser.utc_offset, true))
            .transpose()?;
        Ok((ser, from, to))
    }

    fn list_series(&self, a: &Value) -> Result<Reply, String> {
        let q = s(a, "query").map(str::to_ascii_uppercase);
        let list = self.store.list()?;
        let rows: Vec<Value> = list
            .iter()
            .filter(|x| q.as_ref().is_none_or(|q| x.key.instrument.to_ascii_uppercase().contains(q)))
            .map(|x| {
                let ser = Series {
                    symbol: String::new(),
                    source: String::new(),
                    exchange: String::new(),
                    timeframe: x.key.timeframe.clone(),
                    native: String::new(),
                    utc_offset: x.meta.utc_offset_secs,
                    bars: Default::default(),
                };
                json!({
                    "symbol": x.key.instrument, "source": x.key.source, "exchange": x.meta.exchange,
                    "timeframe": x.key.timeframe, "bars": x.bars, "first": ser.fmt_time(x.first), "last": ser.fmt_time(x.last)
                })
            })
            .collect();
        if rows.is_empty() {
            return Ok(Reply::text(if list.is_empty() {
                format!(
                    "The store at {} is empty. Import data in the app (Data sources) or with `speedycharts-data` / `speedycharts-store import`.",
                    self.store.place()
                )
            } else {
                "No stored symbol matches that query.".to_string()
            }));
        }
        let mut t = format!("{} series in {}:\n", rows.len(), self.store.place());
        for r in rows.iter().take(400) {
            t += &format!(
                "{} | {} | {} | {} bars | {} → {}\n",
                r["symbol"].as_str().unwrap_or(""),
                r["timeframe"].as_str().unwrap_or(""),
                r["source"].as_str().unwrap_or(""),
                r["bars"],
                r["first"].as_str().unwrap_or(""),
                r["last"].as_str().unwrap_or("")
            );
        }
        if rows.len() > 400 {
            t += &format!("… and {} more (use query to narrow)\n", rows.len() - 400);
        }
        Ok(Reply::data(t, json!({ "series": rows })))
    }

    fn get_bars(&self, a: &Value) -> Result<Reply, String> {
        let (ser, from, to) = self.load(a)?;
        let (all_a, all_b) = ser.window(from, to, usize::MAX);
        if all_a == all_b {
            return Err("no bars in that date range".into());
        }
        let (a0, b0) = ser.window(from, to, n(a, "limit", 60, 1000));
        let b = &ser.bars;
        let (hi, lo) = (all_a..all_b).fold((f64::MIN, f64::MAX), |(h, l), i| {
            (h.max(b.high[i]), l.min(b.low[i]))
        });
        let first_close = b.close[all_a];
        let last = all_b - 1;
        let avg_vol = (all_a..all_b).map(|i| b.volume[i]).sum::<f64>() / (all_b - all_a) as f64;
        let summary = json!({
            "symbol": ser.symbol, "timeframe": ser.timeframe, "source": ser.source, "exchange": ser.exchange,
            "built_from": if ser.native != ser.timeframe { Some(&ser.native) } else { None },
            "range": { "first": ser.fmt_time(b.time[all_a]), "last": ser.fmt_time(b.time[last]), "bars": all_b - all_a },
            "last_close": b.close[last],
            "change_pct": if last > all_a { Some((b.close[last] / b.close[last - 1] - 1.0) * 100.0) } else { None },
            "range_change_pct": (b.close[last] / first_close - 1.0) * 100.0,
            "range_high": hi, "range_low": lo, "avg_volume": avg_vol
        });
        let mut t = format!(
            "{} {} ({}{}): {} bars {} → {}. Last close {} ({:+.2}% on the bar, {:+.2}% over the range); range high {}, low {}; average volume {:.0}.\n",
            ser.symbol,
            ser.timeframe,
            if ser.exchange.is_empty() {
                &ser.source
            } else {
                &ser.exchange
            },
            if ser.native != ser.timeframe {
                format!(", built from {} bars", ser.native)
            } else {
                String::new()
            },
            all_b - all_a,
            ser.fmt_time(b.time[all_a]),
            ser.fmt_time(b.time[last]),
            fmt_num(b.close[last]),
            summary["change_pct"].as_f64().unwrap_or(0.0),
            summary["range_change_pct"].as_f64().unwrap_or(0.0),
            fmt_num(hi),
            fmt_num(lo),
            avg_vol
        );
        t += &format!("Last {} bars:\ntime,open,high,low,close,volume\n", b0 - a0);
        let mut rows = Vec::with_capacity(b0 - a0);
        for i in a0..b0 {
            let tm = ser.fmt_time(b.time[i]);
            t += &format!(
                "{tm},{},{},{},{},{}\n",
                fmt_num(b.open[i]),
                fmt_num(b.high[i]),
                fmt_num(b.low[i]),
                fmt_num(b.close[i]),
                b.volume[i]
            );
            rows.push(json!([
                tm,
                b.open[i],
                b.high[i],
                b.low[i],
                b.close[i],
                b.volume[i]
            ]));
        }
        Ok(Reply::data(
            t,
            json!({ "summary": summary, "columns": ["time", "open", "high", "low", "close", "volume"], "bars": rows }),
        ))
    }

    /// A formula over the series, reading other symbols from the store.
    fn formula(&self, a: &Value) -> Result<Reply, String> {
        let text = s(a, "formula").ok_or("formula is required")?;
        let (ser, from, to) = self.load(a)?;
        let look = |p: &formula::Program| -> Result<HashMap<String, Arc<formula::Other>>, String> {
            p.symbols
                .iter()
                .map(|name| {
                    let plain = name.split_once(':').map_or(name.as_str(), |(_, n)| n);
                    let other = self
                        .store
                        .load(plain, Some(&ser.timeframe), None)
                        .map_err(|e| format!("'{name}' in the formula: {e}"))?;
                    Ok((name.clone(), Arc::new(formula::Other::new(other.bars))))
                })
                .collect()
        };
        let p = formula::compile(text, &[], &|_| None).map_err(|e| e.to_string())?;
        let others = look(&p)?;
        let p =
            formula::compile(text, &[], &|n| others.get(n).cloned()).map_err(|e| e.to_string())?;
        let cols = batch(Box::new(p.formula), &ser.bars);
        let (a0, b0) = ser.window(from, to, n(a, "limit", 30, 1000));
        if a0 == b0 {
            return Err("no bars in that date range".into());
        }
        let mut t = format!(
            "{text} on {} {}, last {} bars:\ntime,{}\n",
            ser.symbol,
            ser.timeframe,
            b0 - a0,
            p.names.join(",")
        );
        let mut rows = Vec::new();
        for i in a0..b0 {
            let tm = ser.fmt_time(ser.bars.time[i]);
            let vals: Vec<String> = cols.iter().map(|c| fmt_num(c[i])).collect();
            t += &format!("{tm},{}\n", vals.join(","));
            let vals: Vec<Option<f64>> = cols
                .iter()
                .map(|c| Some(c[i]).filter(|v| v.is_finite()))
                .collect();
            rows.push(json!({ "time": tm, "values": vals }));
        }
        Ok(Reply::data(
            t,
            json!({ "formula": text, "lines": p.names, "rows": rows }),
        ))
    }

    fn find_patterns(&self, a: &Value) -> Result<Reply, String> {
        let (ser, from, to) = self.load(a)?;
        let which = s(a, "which").unwrap_or("all");
        let everyday = a.get("everyday").and_then(Value::as_bool) == Some(true);
        let (a0, b0) = ser.window(from, to, n(a, "limit", 30, 1000));
        let mut t = format!(
            "Candlestick patterns in the last {} bars of {} {}, newest first:\n",
            b0 - a0,
            ser.symbol,
            ser.timeframe
        );
        let mut out = Vec::new();
        for h in patterns::scan(&ser.bars, a0, b0).iter().rev() {
            let k = h.kind();
            let way = match h.value {
                _ if k.neutral => "neutral",
                1.. => "bullish",
                _ => "bearish",
            };
            if (k.everyday && !everyday) || (which != "all" && which != way) {
                continue;
            }
            let tm = ser.fmt_time(ser.bars.time[h.index]);
            t += &format!(
                "{tm}: {}, {way}, {} candle{}\n",
                k.name,
                k.candles,
                if k.candles == 1 { "" } else { "s" }
            );
            out.push(json!({ "time": tm, "id": k.id, "name": k.name, "direction": way, "candles": k.candles, "close": ser.bars.close[h.index] }));
        }
        if out.is_empty() {
            t += "none\n";
        }
        Ok(Reply::data(t, json!({ "patterns": out })))
    }

    fn indicator(&self, a: &Value) -> Result<Reply, String> {
        let (ser, from, to) = self.load(a)?;
        let id = s(a, "id").ok_or("id is required")?;
        let d = def(id).ok_or_else(|| format!("unknown indicator '{id}' (see list_indicators)"))?;
        let params = nums(a, "params");
        let cols = batch(create(id, &params)?, &ser.bars);
        let (a0, b0) = ser.window(from, to, n(a, "limit", 30, 1000));
        if a0 == b0 {
            return Err("no bars in that date range".into());
        }
        let used: Vec<f64> = d
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| params.get(i).copied().unwrap_or(p.default))
            .collect();
        let names: Vec<&str> = d.outputs.iter().map(|o| o.name).collect();
        let mut t = format!(
            "{} ({}) on {} {}, last {} bars:\ntime,close,{}\n",
            d.name,
            d.params
                .iter()
                .zip(&used)
                .map(|(p, v)| format!("{} {v}", p.name))
                .collect::<Vec<_>>()
                .join(", "),
            ser.symbol,
            ser.timeframe,
            b0 - a0,
            names.join(",")
        );
        let mut rows = Vec::new();
        for i in a0..b0 {
            let tm = ser.fmt_time(ser.bars.time[i]);
            let vals: Vec<Value> = cols
                .iter()
                .map(|c| {
                    if c[i].is_finite() {
                        json!(c[i])
                    } else {
                        Value::Null
                    }
                })
                .collect();
            t += &format!(
                "{tm},{},{}\n",
                fmt_num(ser.bars.close[i]),
                cols.iter()
                    .map(|c| fmt_num(c[i]))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            rows.push(json!({ "time": tm, "close": ser.bars.close[i], "values": vals }));
        }
        if !d.levels.is_empty() {
            t += &format!("Guide levels: {:?}\n", d.levels);
        }
        Ok(Reply::data(
            t,
            json!({ "indicator": id, "name": d.name, "params": used, "outputs": names, "rows": rows }),
        ))
    }

    fn snapshot(&self, a: &Value) -> Result<Reply, String> {
        let (ser, from, to) = self.load(a)?;
        let (a0, b0) = ser.window(from, to, n(a, "bars", 150, 2000).max(10));
        if a0 == b0 {
            return Err("no bars in that date range".into());
        }
        let mut overlays = Vec::new();
        let mut panes = Vec::new();
        let mut notes = Vec::new();
        for ind in a
            .get("indicators")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = ind
                .get("id")
                .and_then(Value::as_str)
                .ok_or("each indicator needs an id")?;
            let d =
                def(id).ok_or_else(|| format!("unknown indicator '{id}' (see list_indicators)"))?;
            let params = nums(ind, "params");
            let cols = batch(create(id, &params)?, &ser.bars);
            // Periods always; other settings (multipliers, offsets) when given.
            let used: Vec<String> = d
                .params
                .iter()
                .enumerate()
                .filter(|(i, p)| p.integer || params.get(*i).is_some())
                .map(|(i, p)| fmt_short(params.get(i).copied().unwrap_or(p.default)))
                .collect();
            let title = if used.is_empty() {
                d.id.to_uppercase()
            } else {
                format!("{} {}", d.id.to_uppercase(), used.join(" "))
            };
            let lines: Vec<Line> = d
                .outputs
                .iter()
                .zip(&cols)
                .map(|(o, c)| Line {
                    label: if d.outputs.len() == 1 {
                        title.clone()
                    } else {
                        o.name.to_uppercase()
                    },
                    color: match (d.outputs.len(), ind.get("color").and_then(Value::as_str)) {
                        (1, Some(c)) => snapshot::hex(c),
                        _ => snapshot::hex(o.color),
                    },
                    values: c[a0..b0].to_vec(),
                    histogram: matches!(o.plot, Plot::Histogram),
                })
                .collect();
            let last: Vec<String> = d
                .outputs
                .iter()
                .zip(&cols)
                .filter_map(|(o, c)| {
                    c[..b0]
                        .iter()
                        .rev()
                        .find(|v| v.is_finite())
                        .map(|v| format!("{} {}", o.name, fmt_num(*v)))
                })
                .collect();
            if !last.is_empty() {
                notes.push(format!("{title}: {}", last.join(", ")));
            }
            if d.overlay {
                // A multi-line overlay labels itself once, by its title.
                let k = lines.len();
                for (j, mut l) in lines.into_iter().enumerate() {
                    if k > 1 {
                        l.label = if j == 0 { title.clone() } else { String::new() };
                    }
                    overlays.push(l);
                }
            } else {
                if panes.len() >= 3 {
                    return Err("at most 3 indicator panes".into());
                }
                panes.push(Pane {
                    title,
                    lines,
                    levels: d.levels.to_vec(),
                    range: d.range,
                });
            }
        }
        let mut levels = Vec::new();
        for l in a
            .get("levels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            levels.push(Level {
                price: l
                    .get("price")
                    .and_then(Value::as_f64)
                    .ok_or("each level needs a price")?,
                label: l
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                color: snapshot::hex(l.get("color").and_then(Value::as_str).unwrap_or("#f7a600")),
            });
        }
        let spec = Spec {
            series: &ser,
            a: a0,
            b: b0,
            width: n(a, "width", 1200, 3000) as u32,
            height: n(a, "height", 700, 2000) as u32,
            theme: snapshot::theme(s(a, "theme").unwrap_or("dark")),
            overlays,
            panes,
            levels,
            volume: a.get("volume").and_then(Value::as_bool).unwrap_or(true),
        };
        let png = snapshot::render(&spec)?;
        let b = &ser.bars;
        let mut t = format!(
            "{} {} candles, {} → {} ({} bars{}). Last close {}.",
            ser.symbol,
            ser.timeframe,
            ser.fmt_time(b.time[a0]),
            ser.fmt_time(b.time[b0 - 1]),
            b0 - a0,
            if ser.native != ser.timeframe {
                format!(", built from {} bars", ser.native)
            } else {
                String::new()
            },
            fmt_num(b.close[b0 - 1])
        );
        if !notes.is_empty() {
            t += &format!(" {}.", notes.join("; "));
        }
        Ok(Reply {
            content: vec![
                json!({ "type": "image", "data": base64::engine::general_purpose::STANDARD.encode(&png), "mimeType": "image/png" }),
                json!({ "type": "text", "text": t }),
            ],
            structured: None,
        })
    }

    fn app_status(&self) -> Result<Reply, String> {
        if !self.bridge.connected() {
            return Ok(Reply::data(
                "No SpeedyCharts app is connected. Open it with ?mcp=1 (for example http://localhost:5173/?mcp=1), or switch on \"AI assistant bridge (MCP)\" in the desktop app's command palette. The offline tools (list_series, get_bars, indicator, snapshot, chart) work without it.",
                json!({ "connected": false }),
            ));
        }
        let st = self
            .bridge
            .call("state", json!({}), Duration::from_secs(10))?;
        let mut st2 = st.clone();
        if let Some(o) = st2.as_object_mut() {
            o.insert("connected".into(), json!(true));
        }
        Ok(Reply::data(
            format!("Connected. Active chart: {}", short_state(&st)),
            st2,
        ))
    }

    fn live(&self, cmd: &str, args: Value) -> Result<Reply, String> {
        let r = self.bridge.call(cmd, args, Duration::from_secs(20))?;
        let msg = r
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| "Done.".into());
        let text = match r.get("state") {
            Some(st) => format!("{msg} Active chart: {}", short_state(st)),
            None => format!(
                "{msg}\n{}",
                serde_json::to_string_pretty(&r).unwrap_or_default()
            ),
        };
        Ok(Reply::data(text, r))
    }

    fn draw(&self, tool: &str, points: &[Value], a: &Value) -> Result<Reply, String> {
        let kind: Kind = serde_json::from_value(json!(tool))
            .map_err(|_| format!("unknown drawing tool '{tool}' (see list_drawing_tools)"))?;
        let info = registry::info(kind);
        if info.placement != Placement::Points || info.anchors == 0 {
            return Err(format!(
                "'{tool}' is drawn freehand or point by point in the app; it cannot be placed from here"
            ));
        }
        if info.clicks != info.anchors {
            return Err(format!(
                "'{tool}' derives some of its points in the app; draw it there"
            ));
        }
        if points.len() != info.anchors {
            return Err(format!(
                "'{tool}' needs {} point(s), got {}",
                info.anchors,
                points.len()
            ));
        }
        for p in points {
            p.get("price")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .ok_or("every point needs a numeric price")?;
        }
        if let Some(c) = s(a, "color")
            && !(c.len() == 7
                && c.starts_with('#')
                && c[1..].chars().all(|h| h.is_ascii_hexdigit()))
        {
            return Err("color must be #rrggbb".into());
        }
        self.live(
            "draw",
            json!({ "kind": tool, "points": points, "text": s(a, "text"), "color": s(a, "color") }),
        )
    }
}

fn fmt_short(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

fn short_state(st: &Value) -> String {
    let inds: Vec<String> = st["indicators"]
        .as_array()
        .map(|v| {
            v.iter()
                .map(|i| match i["formula"].as_str() {
                    Some(f) => f.to_string(),
                    None => format!("{} {}", i["id"].as_str().unwrap_or("?"), i["params"]),
                })
                .collect()
        })
        .unwrap_or_default();
    format!(
        "{} {} · last {} · {} drawing(s) · indicators: {}",
        st["symbol"].as_str().unwrap_or("?"),
        st["timeframe"].as_str().unwrap_or("native"),
        st["last"]
            .as_f64()
            .map(fmt_num)
            .unwrap_or_else(|| "?".into()),
        st["drawings"].as_u64().unwrap_or(0),
        if inds.is_empty() {
            "none".into()
        } else {
            inds.join(", ")
        }
    )
}

fn list_indicators(search: Option<&str>) -> Reply {
    let search = search.unwrap_or("").to_lowercase();
    let mut t = String::from("Indicators (id: name; parameters; outputs; overlay or pane):\n");
    let mut out = Vec::new();
    let mut group = "";
    let mut defs: Vec<_> = catalog()
        .iter()
        .filter(|d| {
            [d.id, d.name, d.group]
                .iter()
                .any(|t| t.to_lowercase().contains(&search))
        })
        .collect();
    defs.sort_by_key(|d| d.group);
    for d in defs {
        if d.group != group {
            group = d.group;
            t += &format!("{group}\n");
        }
        let params: Vec<String> = d
            .params
            .iter()
            .map(|p| format!("{} = {} [{}..{}]", p.name, p.default, p.min, p.max))
            .collect();
        let outs: Vec<&str> = d.outputs.iter().map(|o| o.name).collect();
        t += &format!(
            "{}: {}; {}; {}; {}\n",
            d.id,
            d.name,
            if params.is_empty() {
                "no parameters".into()
            } else {
                params.join(", ")
            },
            outs.join(", "),
            if d.overlay { "over price" } else { "own pane" }
        );
        out.push(json!({
            "id": d.id, "name": d.name, "group": d.group, "overlay": d.overlay, "outputs": outs, "levels": d.levels,
            "params": d.params.iter().map(|p| json!({ "name": p.name, "default": p.default, "min": p.min, "max": p.max, "integer": p.integer })).collect::<Vec<_>>()
        }));
    }
    Reply::data(t, json!({ "indicators": out }))
}

fn list_drawing_tools() -> Reply {
    let cat: Value = serde_json::from_str(&registry::catalog_json()).unwrap_or(Value::Null);
    let mut t = String::from("Drawing tools for `draw` (id: name, points):\n");
    let mut out = Vec::new();
    for tool in cat["tools"].as_array().into_iter().flatten() {
        let (anchors, clicks) = (
            tool["anchors"].as_u64().unwrap_or(0),
            tool["clicks"].as_u64().unwrap_or(0),
        );
        if tool["placement"] != "points" || anchors == 0 || anchors != clicks {
            continue;
        }
        t += &format!(
            "{}: {}, {} point(s)\n",
            tool["id"].as_str().unwrap_or(""),
            tool["name"].as_str().unwrap_or(""),
            anchors
        );
        out.push(json!({ "id": tool["id"], "name": tool["name"], "points": anchors, "category": tool["category"] }));
    }
    Reply::data(t, json!({ "tools": out }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::tests::sample_store;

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

    fn text(r: &Reply) -> String {
        r.content
            .iter()
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn every_definition_has_a_valid_schema_and_a_handler() {
        let defs = definitions();
        let (_d, t) = tools();
        for d in defs.as_array().unwrap() {
            assert_eq!(d["inputSchema"]["type"], "object", "{}", d["name"]);
            // A call with no arguments must not be "unknown tool".
            if let Err(e) = t.call(d["name"].as_str().unwrap(), &json!({})) {
                assert!(!e.contains("unknown tool"), "{e}");
            }
        }
    }

    #[test]
    fn formulas_and_patterns_from_the_store() {
        let (_d, t) = tools();
        let r = t
            .call(
                "formula",
                &json!({ "symbol": "RELIANCE", "formula": "close / NSE:RELIANCE; sma(10)", "limit": 3 }),
            )
            .unwrap();
        let st = r.structured.unwrap();
        assert_eq!(st["rows"][2]["values"][0], 1.0);
        assert_eq!(st["lines"].as_array().unwrap().len(), 2);
        let err = |f: &str| {
            t.call("formula", &json!({ "symbol": "RELIANCE", "formula": f }))
                .err()
                .unwrap()
        };
        assert!(err("close / NOPE").contains("NOPE"));
        assert!(!err("close +").is_empty());
        let all = |a: Value| {
            let r = t.call("find_patterns", &a).unwrap();
            r.structured.unwrap()["patterns"].as_array().unwrap().len()
        };
        let every = all(json!({ "symbol": "RELIANCE", "limit": 300, "everyday": true }));
        let bull = all(json!({ "symbol": "RELIANCE", "limit": 300, "which": "bullish" }));
        assert!(bull <= every, "{bull} {every}");
        let r = t
            .call("list_indicators", &json!({ "search": "hull" }))
            .unwrap();
        assert_eq!(r.structured.unwrap()["indicators"][0]["id"], "hma");
    }

    #[test]
    fn bars_and_indicators_from_the_store() {
        let (_d, t) = tools();
        let r = t
            .call("get_bars", &json!({ "symbol": "reliance", "limit": 5 }))
            .unwrap();
        let st = r.structured.unwrap();
        assert_eq!(st["bars"].as_array().unwrap().len(), 5);
        assert_eq!(st["summary"]["range"]["bars"], 300);
        let r = t
            .call(
                "indicator",
                &json!({ "symbol": "RELIANCE", "id": "sma", "params": [10], "limit": 3 }),
            )
            .unwrap();
        let st = r.structured.unwrap();
        let last = st["rows"][2]["values"][0].as_f64().unwrap();
        let (_d2, store) = sample_store();
        let b = store.load("RELIANCE", None, None).unwrap().bars;
        let want = b.close[290..300].iter().sum::<f64>() / 10.0;
        assert!((last - want).abs() < 1e-9);
        assert!(
            t.call("indicator", &json!({ "symbol": "RELIANCE", "id": "nope" }))
                .unwrap_err()
                .contains("unknown indicator")
        );
    }

    #[test]
    fn snapshot_is_a_png_of_the_requested_size() {
        let (_d, t) = tools();
        let r = t
            .call(
                "snapshot",
                &json!({ "symbol": "RELIANCE", "bars": 120, "width": 900, "height": 600,
                         "indicators": [{ "id": "ema", "params": [20] }, { "id": "bollinger" }, { "id": "rsi" }, { "id": "macd" }],
                         "levels": [{ "price": 1250, "label": "resistance" }] }),
            )
            .unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(r.content[0]["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let img = tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert_eq!((img.width(), img.height()), (900, 600));
        assert!(text(&r).contains("120 bars"));
        // Intraday, resampled.
        let r = t
            .call(
                "snapshot",
                &json!({ "symbol": "RELIANCE", "timeframe": "15m", "theme": "light" }),
            )
            .unwrap();
        assert!(text(&r).contains("built from 1m bars"));
    }

    #[test]
    fn drawings_are_checked_before_reaching_the_app() {
        let (_d, t) = tools();
        let p = json!({ "price": 1 });
        assert!(
            t.call("draw", &json!({ "tool": "nope", "points": [] }))
                .unwrap_err()
                .contains("unknown drawing tool")
        );
        assert!(
            t.call("draw", &json!({ "tool": "rectangle", "points": [p] }))
                .unwrap_err()
                .contains("needs 2 point")
        );
        assert!(
            t.call("draw", &json!({ "tool": "brush", "points": [p] }))
                .unwrap_err()
                .contains("freehand")
        );
        assert!(
            t.call("draw_level", &json!({ "price": 1, "color": "red" }))
                .unwrap_err()
                .contains("#rrggbb")
        );
        // Valid, but no app is connected.
        assert!(
            t.call("draw_level", &json!({ "price": 1250 }))
                .unwrap_err()
                .contains("not connected")
        );
        let tools = list_drawing_tools().structured.unwrap();
        let ids: Vec<&str> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["id"].as_str())
            .collect();
        assert!(
            ids.contains(&"horizontal_line")
                && ids.contains(&"trendline")
                && ids.contains(&"fib_retracement")
        );
        assert!(!ids.contains(&"brush"));
    }
}
