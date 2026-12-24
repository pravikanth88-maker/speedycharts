//! `speedycharts-mcp`: a Model Context Protocol server for SpeedyCharts.
//!
//! AI assistants (Claude Desktop, Claude Code, other MCP clients) start it and talk to it
//! over stdin/stdout (JSON-RPC 2.0, one message per line). It offers:
//! - offline tools on the local store: list series, read bars, compute indicators, and
//!   render chart snapshots as PNG (no app or GPU needed), and draw a hundred other chart
//!   types from given data or stored symbols;
//! - live tools on an open SpeedyCharts app, through a localhost bridge: open a chart,
//!   add indicators, draw levels and trendlines, list or clear drawings, set the range.
//!
//! View-only: SpeedyCharts has no trading, and nothing here can place an order.
//!
//!   speedycharts-mcp [--store DIR] [--bridge-port PORT | --no-bridge]
//!
//! The store is `--store`, else `SPEEDYCHARTS_STORE`, else the app's default store.
//! Logs go to stderr; stdout carries only protocol messages.

mod bridge;
mod data;
mod plots;
mod snapshot;
mod tools;

use serde_json::{Value, json};
use std::io::{BufRead, Write};

/// Protocol versions this server speaks, newest first.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "SpeedyCharts is a local charting app. Use list_series to see the stored symbols, get_bars, indicator and formula for numbers, find_patterns for candlestick patterns, and snapshot to look at a price chart (it returns a PNG and needs no app). chart draws over a hundred other types (bar, pie, treemap, sankey, box, heatmap, 3D surface, renko, drawdown, efficient frontier and more) from data you give or from stored symbols; list_chart_types says what each needs. The live tools (open_chart, add_indicator, add_formula, show_patterns, draw_level, draw_trendline, draw, list_drawings, clear_drawings, set_visible_range, show_chart) act on the user's open SpeedyCharts window; call app_status first to see whether one is connected. Everything is view-only: there is no trading.";

fn main() {
    let mut store = None;
    let mut port = Some(bridge::DEFAULT_PORT);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--store" => store = args.next().map(std::path::PathBuf::from),
            "--bridge-port" => port = args.next().and_then(|p| p.parse().ok()),
            "--no-bridge" => port = None,
            "--version" => {
                println!("speedycharts-mcp {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                eprintln!(
                    "usage: speedycharts-mcp [--store DIR] [--bridge-port PORT | --no-bridge]"
                );
                return;
            }
            other => {
                eprintln!("speedycharts-mcp: unknown argument '{other}'");
                std::process::exit(2);
            }
        }
    }
    let store = match store.map_or_else(data::Store::open, |dir| Ok(data::Store::new(dir))) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("speedycharts-mcp: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "speedycharts-mcp {}: store {}",
        env!("CARGO_PKG_VERSION"),
        store.place()
    );
    let bridge = match port {
        Some(p) => bridge::Bridge::start(p),
        None => bridge::Bridge::default(),
    };
    let server = Server {
        tools: tools::Tools { store, bridge },
    };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = server.handle_line(&line) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
    }
}

struct Server {
    tools: tools::Tools,
}

impl Server {
    /// One incoming line (a message or a batch); the reply line, if any.
    fn handle_line(&self, line: &str) -> Option<String> {
        match serde_json::from_str::<Value>(line) {
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}")).to_string()),
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> = batch.iter().filter_map(|m| self.handle(m)).collect();
                (!replies.is_empty()).then(|| Value::Array(replies).to_string())
            }
            Ok(m) => self.handle(&m).map(|r| r.to_string()),
        }
    }

    fn handle(&self, m: &Value) -> Option<Value> {
        let id = m.get("id").cloned();
        let method = m.get("method").and_then(Value::as_str);
        let (Some(id), Some(method)) = (id, method) else {
            // A notification (no id) or a response to us: nothing to send back.
            return None;
        };
        let params = m.get("params").cloned().unwrap_or(json!({}));
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or("");
                let version = VERSIONS
                    .iter()
                    .find(|v| **v == asked)
                    .unwrap_or(&VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "speedycharts", "title": "SpeedyCharts", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                Ok(match self.tools.call(name, &args) {
                    Ok(r) => {
                        let mut v = json!({ "content": r.content, "isError": false });
                        if let Some(s) = r.structured {
                            v["structuredContent"] = s;
                        }
                        v
                    }
                    Err(e) => {
                        json!({ "content": [{ "type": "text", "text": e }], "isError": true })
                    }
                })
            }
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, msg)) => error(id, code, &msg),
        })
    }
}

fn error(id: Value, code: i64, msg: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> (tempfile::TempDir, Server) {
        let (d, store) = data::tests::sample_store();
        (
            d,
            Server {
                tools: tools::Tools {
                    store,
                    bridge: bridge::Bridge::default(),
                },
            },
        )
    }

    fn call(s: &Server, line: &str) -> Value {
        serde_json::from_str(&s.handle_line(line).unwrap()).unwrap()
    }

    #[test]
    fn handshake_lists_tools_and_calls_one() {
        let (_d, s) = server();
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "speedycharts");
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":"x","method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
        );
        assert_eq!(r["result"]["protocolVersion"], VERSIONS[0]);
        assert!(
            s.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .is_none()
        );
        let r = call(&s, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for want in [
            "list_series",
            "get_bars",
            "indicator",
            "snapshot",
            "open_chart",
            "draw_level",
            "list_drawings",
        ] {
            assert!(names.contains(&want), "{want}");
        }
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_series","arguments":{}}}"#,
        );
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(
            r["result"]["structuredContent"]["series"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        // Tool failures are results with isError, not protocol errors.
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_bars","arguments":{"symbol":"NOPE"}}}"#,
        );
        assert_eq!(r["result"]["isError"], true);
        let r = call(&s, r#"{"jsonrpc":"2.0","id":5,"method":"nope"}"#);
        assert_eq!(r["error"]["code"], -32601);
        let r = call(&s, "{not json");
        assert_eq!(r["error"]["code"], -32700);
    }
}
