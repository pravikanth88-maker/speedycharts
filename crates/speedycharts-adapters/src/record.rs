//! Recording trades and order books for the order-flow charts: Kite's live quotes, and
//! Binance's public streams on a connection of their own.

use crate::{Error, Result, err, ticker};
use speedycharts_model::flow::{Depth, Estimator, Snapshot, Trade};
use speedycharts_store::flow::{FlowStore, FlowWriter};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tungstenite::{Message, stream::MaybeTlsStream};

pub const KITE: &str = "kite";
pub const BINANCE: &str = "binance";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn text(e: speedycharts_store::StoreError) -> Error {
    Error(e.0)
}

/// The market as a chart or a recording needs it, from one of Kite's quotes.
pub fn snapshot(q: &ticker::Quote) -> Snapshot {
    Snapshot {
        time_ms: q.time * 1000,
        last: q.last,
        volume: q.volume,
        bid: q.bids[0][0],
        ask: q.asks[0][0],
    }
}

fn levels(l: &[[f64; 2]; 5]) -> Vec<(f64, f64)> {
    l.iter()
        .filter(|x| x[0] > 0.0)
        .map(|x| (x[0], x[1]))
        .collect()
}

struct Recording {
    writer: FlowWriter,
    estimator: Estimator,
}

/// Records some of the instruments Kite's quotes come in for. Sides are estimated.
pub struct KiteRecorder {
    store: FlowStore,
    open: BTreeMap<String, Recording>,
}

impl KiteRecorder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            store: FlowStore::new(root),
            open: BTreeMap::new(),
        }
    }

    /// A quote of an instrument to record ("NSE:RELIANCE").
    pub fn quote(&mut self, key: &str, q: &ticker::Quote) -> Result<()> {
        if q.time <= 0 {
            return Ok(());
        }
        let at = q.time * 1000;
        if !self.open.contains_key(key) {
            let r = Recording {
                writer: self.store.record(KITE, key, true, at).map_err(text)?,
                estimator: Estimator::default(),
            };
            self.open.insert(key.to_string(), r);
        }
        let r = self.open.get_mut(key).expect("just made");
        if let Some(t) = r.estimator.push(snapshot(q)) {
            r.writer.trade(t).map_err(text)?;
        }
        let d = Depth {
            time_ms: at,
            bids: levels(&q.bids),
            asks: levels(&q.asks),
        };
        if d.bids.is_empty() && d.asks.is_empty() {
            r.writer.alive(at).map_err(text)
        } else {
            r.writer.book(d).map_err(text)
        }
    }

    /// Put everything heard so far of one instrument on disk.
    pub fn flush(&mut self, key: &str) -> Result<()> {
        match self.open.get_mut(key) {
            Some(r) => r.writer.flush().map_err(text),
            None => Ok(()),
        }
    }

    /// Stop recording everything `keep` refuses (all of it when the stream broke off).
    pub fn stop(&mut self, keep: impl Fn(&str) -> bool) -> Result<()> {
        let gone: Vec<String> = self.open.keys().filter(|k| !keep(k)).cloned().collect();
        for k in gone {
            if let Some(r) = self.open.remove(&k) {
                r.writer.finish().map_err(text)?;
            }
        }
        Ok(())
    }
}

impl Drop for KiteRecorder {
    fn drop(&mut self) {
        let _ = self.stop(|_| false);
    }
}

/// One message of Binance's combined stream.
enum Heard {
    /// With the exchange's time for the message.
    Trade(Trade, i64),
    Book(Depth),
}

/// `now`: the exchange's time, as far as known.
fn parse(text: &str, now: i64) -> Option<Heard> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let d = &v["data"];
    let num = |v: &serde_json::Value| v.as_str()?.parse::<f64>().ok();
    if v["stream"].as_str()?.ends_with("@trade") {
        let t = Trade {
            time_ms: d["T"].as_i64()?,
            price: num(&d["p"])?,
            size: num(&d["q"])?,
            // `m`: the buyer was waiting in the book, so the seller started the trade.
            buy: !d["m"].as_bool()?,
        };
        return Some(Heard::Trade(t, d["E"].as_i64().unwrap_or(t.time_ms)));
    }
    let side = |k: &str| -> Option<Vec<(f64, f64)>> {
        d[k].as_array()?
            .iter()
            .map(|l| Some((num(&l[0])?, num(&l[1])?)))
            .collect()
    };
    // Partial books carry no time of their own.
    Some(Heard::Book(Depth {
        time_ms: now,
        bids: side("bids")?,
        asks: side("asks")?,
    }))
}

/// Records every trade of one Binance symbol, and the best 20 levels of its book once a
/// second, until dropped.
pub struct BinanceRecorder {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

const HOST: &str = "data-stream.binance.vision";

impl BinanceRecorder {
    pub fn start(
        root: impl Into<PathBuf>,
        symbol: &str,
        on_info: impl Fn(String) + Send + 'static,
    ) -> Result<Self> {
        if symbol.is_empty() || !symbol.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return err(format!("bad Binance symbol {symbol:?}"));
        }
        let (root, symbol) = (root.into(), symbol.to_uppercase());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let store = FlowStore::new(root);
            let mut tries = 0u32;
            while !stopped.load(Ordering::Relaxed) {
                let since = Instant::now();
                match record(&store, &symbol, &stopped) {
                    Ok(()) => return,
                    Err(e) => on_info(format!("Recording {symbol}: {e}")),
                }
                if since.elapsed() > Duration::from_secs(30) {
                    tries = 0;
                }
                let until = Instant::now() + Duration::from_secs(1 << tries.min(5));
                tries += 1;
                while Instant::now() < until && !stopped.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for BinanceRecorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One connection, from opening to its end. `Ok` when asked to stop.
fn record(store: &FlowStore, symbol: &str, stop: &AtomicBool) -> Result<()> {
    let s = symbol.to_lowercase();
    let address = format!("wss://{HOST}/stream?streams={s}@trade/{s}@depth20");
    let down = |what: &str| Error(format!("Binance: {what}"));
    let tcp = (HOST, 443)
        .to_socket_addrs()
        .map_err(|_| down("no DNS"))?
        .find_map(|a| TcpStream::connect_timeout(&a, Duration::from_secs(10)).ok())
        .ok_or_else(|| down("no connection"))?;
    tcp.set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|_| down("socket"))?;
    let (mut ws, _) =
        tungstenite::client_tls(address, tcp).map_err(|_| down("handshake failed"))?;
    if let MaybeTlsStream::Rustls(t) = ws.get_mut() {
        t.sock
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|_| down("socket"))?;
    }
    // Starts with the first trade: only trades tell the exchange's time, and this
    // computer's clock may be off by `skew`.
    let mut w: Option<FlowWriter> = None;
    let mut skew = 0;
    let mut heard = Instant::now();
    let end = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                heard = Instant::now();
                match (parse(t.as_str(), now_ms() + skew), &mut w) {
                    (Some(Heard::Trade(t, sent)), Some(w)) => {
                        skew = sent - now_ms();
                        w.trade(t).map_err(text)?;
                    }
                    (Some(Heard::Trade(t, sent)), None) => {
                        skew = sent - now_ms();
                        let mut first = store
                            .record(BINANCE, symbol, false, t.time_ms)
                            .map_err(text)?;
                        first.trade(t).map_err(text)?;
                        w = Some(first);
                    }
                    (Some(Heard::Book(d)), Some(w)) => w.book(d).map_err(text)?,
                    _ => {}
                }
            }
            Ok(Message::Close(_)) => break Err(down("closed the connection")),
            Ok(_) => heard = Instant::now(),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break Err(down("the connection dropped")),
        }
        // The book alone comes once a second.
        if heard.elapsed() > Duration::from_secs(15) {
            break Err(down("went quiet"));
        }
    };
    let _ = ws.close(None);
    if let Some(w) = w {
        w.finish().map_err(text)?;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binance_messages() {
        let t = r#"{"stream":"btcusdt@trade","data":{"e":"trade","E":1700000000125,"t":1,"p":"100.5","q":"0.25","T":1700000000123,"m":true}}"#;
        let Some(Heard::Trade(x, sent)) = parse(t, 0) else {
            panic!()
        };
        assert_eq!(sent, 1700000000125);
        assert_eq!(
            (x.time_ms, x.price, x.size, x.buy),
            (1700000000123, 100.5, 0.25, false)
        );
        let b = r#"{"stream":"btcusdt@depth20","data":{"lastUpdateId":1,"bids":[["99","1"],["98","2"]],"asks":[["101","3"]]}}"#;
        let Some(Heard::Book(d)) = parse(b, 7) else {
            panic!()
        };
        assert_eq!((d.time_ms, d.bids.len(), d.asks[0]), (7, 2, (101.0, 3.0)));
        assert!(parse("{}", 0).is_none());
        assert!(BinanceRecorder::start(".", "BTC/../X", |_| {}).is_err());
    }

    #[test]
    fn kite_quotes_are_recorded_with_their_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let q = |time, last, volume| ticker::Quote {
            time,
            last,
            volume,
            bids: [[last - 0.05, 10.0]; 5],
            asks: [[last + 0.05, 20.0]; 5],
            ..Default::default()
        };
        let mut r = KiteRecorder::new(dir.path());
        for (t, p, v) in [
            (100, 10.0, 1000.0),
            (101, 10.05, 1100.0),
            (102, 10.0, 1150.0),
        ] {
            r.quote("NSE:X", &q(t, p, v)).unwrap();
        }
        r.stop(|_| false).unwrap(); // the line dropped
        r.quote("NSE:X", &q(200, 10.0, 5000.0)).unwrap();
        r.quote("NSE:X", &q(201, 10.05, 5010.0)).unwrap();
        drop(r);
        let got = FlowStore::new(dir.path())
            .read(KITE, "NSE:X", 0, i64::MAX)
            .unwrap();
        let sizes: Vec<_> = got.trades.iter().map(|t| (t.size, t.buy)).collect();
        assert_eq!(sizes, [(100.0, true), (50.0, false), (10.0, true)]);
        assert_eq!(got.gaps, [(102_000, 200_000)]);
        assert!(got.estimated);
        assert_eq!(got.books.len(), 5);
    }
}
