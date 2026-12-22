//! The link to a running SpeedyCharts app, for the live tools.
//!
//! The server listens on 127.0.0.1 only. The app, opened with `?mcp=1` (or the desktop
//! app with the bridge switched on), long-polls `GET /next` for a command and posts what
//! it did to `POST /result`. Commands only flow from this server to the app; requests
//! from any other web origin are refused, so a web page cannot pose as the app.
//! Everything is view-only: charts, indicators, drawings and the visible range.

use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 8779;
/// How long `/next` holds a request open when there is nothing to do.
const LONG_POLL: Duration = Duration::from_secs(20);
/// The app counts as connected if it polled this recently.
const ALIVE: Duration = Duration::from_secs(30);

/// Web origins the app runs at: the dev server, `vite preview`, and the desktop webview.
const ORIGINS: &[&str] = &[
    "http://localhost:5173",
    "http://127.0.0.1:5173",
    "http://localhost:4173",
    "http://127.0.0.1:4173",
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

#[derive(Default)]
struct Inner {
    next_id: u64,
    queue: VecDeque<Value>,
    results: HashMap<u64, Value>,
    last_poll: Option<Instant>,
    /// Counts polls, so that only the newest takes commands.
    polls: u64,
    /// Ids handed to the app and not answered yet.
    taken: Vec<u64>,
}

#[derive(Clone, Default)]
pub struct Bridge {
    inner: Arc<(Mutex<Inner>, Condvar)>,
    /// Why the listener is not running, if it is not.
    down: Arc<Mutex<Option<String>>>,
}

impl Bridge {
    /// Listen on 127.0.0.1:`port` on background threads. A port in use leaves the
    /// bridge down (the live tools then say why); the other tools still work.
    pub fn start(port: u16) -> Self {
        let b = Bridge::default();
        match tiny_http::Server::http(("127.0.0.1", port)) {
            Ok(server) => {
                let b2 = b.clone();
                std::thread::spawn(move || {
                    for req in server.incoming_requests() {
                        let b3 = b2.clone();
                        std::thread::spawn(move || b3.handle(req));
                    }
                });
            }
            Err(e) => {
                *b.down.lock().unwrap() = Some(format!(
                    "the live bridge could not listen on 127.0.0.1:{port} ({e}); is another SpeedyCharts MCP server running?"
                ));
            }
        }
        b
    }

    pub fn connected(&self) -> bool {
        self.inner
            .0
            .lock()
            .unwrap()
            .last_poll
            .is_some_and(|t| t.elapsed() < ALIVE)
    }

    /// Send `cmd` (with `args`) to the app and wait for its answer.
    pub fn call(&self, cmd: &str, args: Value, timeout: Duration) -> Result<Value, String> {
        if let Some(why) = self.down.lock().unwrap().clone() {
            return Err(why);
        }
        if !self.connected() {
            return Err(
                "SpeedyCharts is not connected. Open the app with ?mcp=1 (for example http://localhost:5173/?mcp=1), or switch on \"AI assistant bridge (MCP)\" in the desktop app's command palette, then try again."
                    .into(),
            );
        }
        let (lock, cv) = &*self.inner;
        let id = {
            let mut s = lock.lock().unwrap();
            s.next_id += 1;
            let id = s.next_id;
            s.queue
                .push_back(json!({ "id": id, "cmd": cmd, "args": args }));
            id
        };
        cv.notify_all();
        let deadline = Instant::now() + timeout;
        let mut s = lock.lock().unwrap();
        loop {
            if let Some(r) = s.results.remove(&id) {
                return if r["ok"].as_bool() == Some(true) {
                    Ok(r["data"].clone())
                } else {
                    Err(r["error"]
                        .as_str()
                        .unwrap_or("the app reported an error")
                        .to_string())
                };
            }
            let now = Instant::now();
            if now >= deadline {
                s.queue.retain(|c| c["id"].as_u64() != Some(id));
                s.taken.retain(|&t| t != id);
                return Err(format!(
                    "the app did not answer '{cmd}' within {}s",
                    timeout.as_secs()
                ));
            }
            s = cv.wait_timeout(s, deadline - now).unwrap().0;
        }
    }

    /// The next command for the app, waiting up to `wait` for one. A page that reloads
    /// leaves its last poll waiting here, so a command goes only to the newest poll.
    fn next(&self, wait: Duration) -> Option<Value> {
        let (lock, cv) = &*self.inner;
        let deadline = Instant::now() + wait;
        let mut s = lock.lock().unwrap();
        s.polls += 1;
        let mine = s.polls;
        loop {
            s.last_poll = Some(Instant::now());
            if s.polls == mine
                && let Some(c) = s.queue.pop_front()
            {
                if let Some(id) = c["id"].as_u64() {
                    s.taken.push(id);
                }
                return Some(c);
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            s = cv.wait_timeout(s, deadline - now).unwrap().0;
        }
    }

    fn answer(&self, r: Value) -> Result<(), String> {
        let id = r["id"].as_u64().ok_or("result without an id")?;
        let (lock, cv) = &*self.inner;
        let mut s = lock.lock().unwrap();
        if !s.taken.contains(&id) {
            return Err("no command with that id is waiting".into());
        }
        s.taken.retain(|&t| t != id);
        s.results.insert(id, r);
        cv.notify_all();
        Ok(())
    }

    fn handle(&self, mut req: tiny_http::Request) {
        let origin = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("Origin"))
            .map(|h| h.value.as_str().to_string());
        // Browsers always send Origin on these cross-origin requests; a missing one is a
        // local non-browser client, which can reach this port anyway.
        if let Some(o) = &origin
            && !ORIGINS.contains(&o.as_str())
        {
            let _ = req.respond(
                tiny_http::Response::from_string("origin not allowed").with_status_code(403),
            );
            return;
        }
        let cors = |r: tiny_http::Response<std::io::Cursor<Vec<u8>>>| {
            let mut r = r;
            if let Some(o) = &origin {
                for (k, v) in [
                    ("Access-Control-Allow-Origin", o.as_str()),
                    ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
                    ("Access-Control-Allow-Headers", "content-type"),
                    ("Access-Control-Allow-Private-Network", "true"),
                    ("Vary", "Origin"),
                    ("Cross-Origin-Resource-Policy", "cross-origin"),
                ] {
                    r = r.with_header(tiny_http::Header::from_bytes(k, v).unwrap());
                }
            }
            r
        };
        let path = req.url().split('?').next().unwrap_or("").to_string();
        let resp = match (req.method(), path.as_str()) {
            (tiny_http::Method::Options, _) => {
                tiny_http::Response::from_data(Vec::new()).with_status_code(204)
            }
            (tiny_http::Method::Get, "/next") => match self.next(LONG_POLL) {
                Some(c) => json_resp(&c),
                None => tiny_http::Response::from_data(Vec::new()).with_status_code(204),
            },
            (tiny_http::Method::Get, "/ping") => {
                json_resp(&json!({ "speedycharts_mcp": env!("CARGO_PKG_VERSION") }))
            }
            (tiny_http::Method::Post, "/result") => {
                let mut body = String::new();
                let _ = req.as_reader().take(32 << 20).read_to_string(&mut body);
                match serde_json::from_str::<Value>(&body)
                    .map_err(|e| e.to_string())
                    .and_then(|v| self.answer(v))
                {
                    Ok(()) => tiny_http::Response::from_data(Vec::new()).with_status_code(204),
                    Err(e) => tiny_http::Response::from_string(e).with_status_code(400),
                }
            }
            _ => tiny_http::Response::from_string("not found").with_status_code(404),
        };
        let _ = req.respond(cors(resp));
    }
}

fn json_resp(v: &Value) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_data(v.to_string().into_bytes())
        .with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_reaches_the_app_and_comes_back() {
        let b = Bridge::default();
        assert!(
            b.call("state", json!({}), Duration::from_millis(10))
                .unwrap_err()
                .contains("not connected")
        );
        // The app polls (nothing yet), then answers the command it gets.
        assert!(b.next(Duration::from_millis(1)).is_none());
        let app = b.clone();
        let t = std::thread::spawn(move || {
            let c = app.next(Duration::from_secs(5)).unwrap();
            assert_eq!(c["cmd"], "open");
            assert_eq!(c["args"]["symbol"], "RELIANCE");
            app.answer(json!({ "id": c["id"], "ok": true, "data": { "symbol": "RELIANCE" } }))
                .unwrap();
            let c = app.next(Duration::from_secs(5)).unwrap();
            app.answer(json!({ "id": c["id"], "ok": false, "error": "no such symbol" }))
                .unwrap();
        });
        let r = b
            .call(
                "open",
                json!({ "symbol": "RELIANCE" }),
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(r["symbol"], "RELIANCE");
        assert_eq!(
            b.call("open", json!({ "symbol": "X" }), Duration::from_secs(5))
                .unwrap_err(),
            "no such symbol"
        );
        t.join().unwrap();
        // Answers to unknown ids are refused.
        assert!(b.answer(json!({ "id": 99, "ok": true })).is_err());
    }

    #[test]
    fn a_poll_left_by_a_reloaded_page_takes_no_commands() {
        let b = Arc::new(Bridge::default());
        let poll = |b: &Arc<Bridge>| {
            let b = b.clone();
            std::thread::spawn(move || b.next(Duration::from_millis(600)))
        };
        let old = poll(&b);
        std::thread::sleep(Duration::from_millis(100));
        let new = poll(&b);
        std::thread::sleep(Duration::from_millis(100));
        let _ = b.call("state", json!({}), Duration::from_millis(200));
        assert!(old.join().unwrap().is_none());
        assert_eq!(new.join().unwrap().unwrap()["cmd"], "state");
    }

    #[test]
    fn unanswered_calls_time_out_and_are_withdrawn() {
        let b = Bridge::default();
        b.next(Duration::from_millis(1));
        let e = b
            .call("state", json!({}), Duration::from_millis(50))
            .unwrap_err();
        assert!(e.contains("did not answer"));
        assert!(b.next(Duration::from_millis(1)).is_none());
    }

    #[test]
    fn http_refuses_other_origins_and_serves_the_app() {
        let port = 18779;
        let b = Bridge::start(port);
        assert!(b.down.lock().unwrap().is_none());
        let get = |origin: &str| {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET /ping HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: {origin}\r\nConnection: close\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        assert!(get("https://evil.example").starts_with("HTTP/1.1 403"));
        let ok = get("http://localhost:5173");
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("Access-Control-Allow-Origin: http://localhost:5173"));
    }
}
