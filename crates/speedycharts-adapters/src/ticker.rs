//! Kite's live quotes (https://kite.trade/docs/connect/v3/websocket/): one WebSocket for
//! every instrument on screen, on its own thread, reconnecting by itself.
//!
//! Market data only. Kite also sends the account's order updates on this socket as text
//! messages; they are dropped unread.
//!
//! Kite sends snapshots (about one a second per instrument), not every trade: the last
//! price, the day's volume and the day's open, high and low.

use crate::{Error, Result, err, kite};
use serde::Serialize;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

/// Kite allows this many instruments on one connection.
pub const MAX_INSTRUMENTS: usize = 3000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the reader looks for new subscriptions.
const POLL: Duration = Duration::from_millis(100);
/// Kite sends a heartbeat every couple of seconds, so a quiet socket is a dead one.
const SILENCE: Duration = Duration::from_secs(15);

/// One instrument's snapshot. Times are UTC seconds; 0 when Kite sent none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    #[serde(skip)]
    pub token: u32,
    pub last: f64,
    /// Volume traded today (0 for an index).
    pub volume: f64,
    /// The day so far.
    pub open: f64,
    pub high: f64,
    pub low: f64,
    /// The previous day's close.
    pub prev_close: f64,
    /// When the last trade happened (the exchange's time, for an index).
    pub trade_time: i64,
    /// The exchange's time for this snapshot.
    pub time: i64,
    pub oi: f64,
    /// The best five offers to buy and to sell, best first: price and quantity (zeros
    /// where there is none; an index has none).
    pub bids: [[f64; 2]; 5],
    pub asks: [[f64; 2]; 5],
}

/// The low byte of a token is its exchange segment, which sets the price scale.
fn divisor(token: u32) -> f64 {
    match token & 0xff {
        3 => 10_000_000.0, // NSE currency derivatives
        6 => 10_000.0,     // BSE currency derivatives
        _ => 100.0,
    }
}

const INDICES: u32 = 9;

fn parse_packet(p: &[u8]) -> Option<Quote> {
    let int = |i: usize| {
        p.get(i..i + 4)
            .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
    };
    let token = int(0)?;
    let div = divisor(token);
    let price = |i: usize| int(i).map(|v| v as i32 as f64 / div);
    let count = |i: usize| int(i).map_or(0.0, f64::from);
    let time = |i: usize| int(i).map_or(0, i64::from);
    let mut q = Quote {
        token,
        last: price(4)?,
        ..Default::default()
    };
    if token & 0xff == INDICES {
        if p.len() >= 28 {
            q.high = price(8)?;
            q.low = price(12)?;
            q.open = price(16)?;
            q.prev_close = price(20)?;
        }
        if p.len() >= 32 {
            q.time = time(28);
            q.trade_time = q.time;
        }
    } else {
        if p.len() >= 44 {
            q.volume = count(16);
            q.open = price(28)?;
            q.high = price(32)?;
            q.low = price(36)?;
            q.prev_close = price(40)?;
        }
        if p.len() >= 64 {
            q.trade_time = time(44);
            q.oi = count(48);
            q.time = time(60);
        }
        if p.len() >= 184 {
            for i in 0..5 {
                // Quantity, price, number of orders.
                q.bids[i] = [price(68 + i * 12)?, count(64 + i * 12)];
                q.asks[i] = [price(128 + i * 12)?, count(124 + i * 12)];
            }
        }
    }
    Some(q)
}

/// The quotes in one binary message. A heartbeat (one byte) has none, and a message cut
/// short gives the packets before the cut.
pub fn parse_message(b: &[u8]) -> Vec<Quote> {
    let short = |i: usize| {
        b.get(i..i + 2)
            .map(|x| u16::from_be_bytes([x[0], x[1]]) as usize)
    };
    let Some(n) = short(0) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(n.min(MAX_INSTRUMENTS));
    let mut at = 2;
    for _ in 0..n {
        let Some(packet) = short(at).and_then(|len| b.get(at + 2..at + 2 + len)) else {
            break;
        };
        out.extend(parse_packet(packet));
        at += 2 + packet.len();
    }
    out
}

/// What the ticker tells its owner, on the ticker's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Connected,
    /// The connection dropped; the next try is in `retry_secs`.
    Disconnected {
        why: String,
        retry_secs: u64,
    },
    /// Trying again won't help (no session, or Kite refused it): the ticker has ended.
    Stopped(String),
    Quotes(Vec<Quote>),
}

/// A running connection. Dropping it closes the socket.
pub struct Ticker {
    tx: Sender<BTreeSet<u32>>,
    thread: std::thread::JoinHandle<()>,
}

impl Ticker {
    /// Live quotes for `tokens`, with the session in the keychain.
    pub fn start(tokens: BTreeSet<u32>, on_event: impl Fn(Event) + Send + 'static) -> Self {
        Self::start_with(kite::ticker_url, tokens, on_event)
    }

    /// As [`Ticker::start`], asking `url` for the address at each connection.
    fn start_with(
        url: impl Fn() -> Result<String> + Send + 'static,
        tokens: BTreeSet<u32>,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let thread = std::thread::spawn(move || run(&url, tokens, &rx, &on_event));
        Self { tx, thread }
    }

    /// Replace the set of instruments.
    pub fn set(&self, tokens: BTreeSet<u32>) {
        let _ = self.tx.send(tokens);
    }

    /// Whether the ticker is still trying (false after [`Event::Stopped`]).
    pub fn running(&self) -> bool {
        !self.thread.is_finished()
    }
}

/// How a connection ended.
enum End {
    /// The owner dropped the ticker.
    Closed,
    Refused(String),
    Lost(String),
}

fn run(
    url: &dyn Fn() -> Result<String>,
    mut tokens: BTreeSet<u32>,
    rx: &Receiver<BTreeSet<u32>>,
    on_event: &dyn Fn(Event),
) {
    let mut tries = 0u32;
    loop {
        let end = match url() {
            Err(e) => End::Refused(e.0),
            Ok(u) => match connect(&u) {
                Err(end) => end,
                Ok(mut ws) => {
                    on_event(Event::Connected);
                    let since = Instant::now();
                    let end = stream(&mut ws, &mut tokens, rx, on_event);
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    // A connection that held starts the back-off afresh.
                    if since.elapsed() > Duration::from_secs(30) {
                        tries = 0;
                    }
                    end
                }
            },
        };
        let why = match end {
            End::Closed => return,
            End::Refused(why) => return on_event(Event::Stopped(why)),
            End::Lost(why) => why,
        };
        // 1 s, 2 s, 4 s … up to 30 s.
        let retry_secs = (1u64 << tries.min(5)).min(30);
        tries += 1;
        on_event(Event::Disconnected { why, retry_secs });
        let until = Instant::now() + Duration::from_secs(retry_secs);
        loop {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(t) => tokens = t,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// Errors here name what failed, never the address: it carries the access token.
fn connect(address: &str) -> std::result::Result<Socket, End> {
    let lost = |what: &str| End::Lost(format!("could not reach Kite's live quotes ({what})"));
    let u = url::Url::parse(address).map_err(|_| lost("bad address"))?;
    let host = u.host_str().ok_or_else(|| lost("bad address"))?;
    let port = u
        .port_or_known_default()
        .ok_or_else(|| lost("bad address"))?;
    let addrs = (host, port).to_socket_addrs().map_err(|_| lost("no DNS"))?;
    let tcp = addrs
        .into_iter()
        .find_map(|a| TcpStream::connect_timeout(&a, CONNECT_TIMEOUT).ok())
        .ok_or_else(|| lost("no connection"))?;
    let timeouts = |t: &TcpStream, read| {
        t.set_read_timeout(Some(read))
            .and_then(|()| t.set_write_timeout(Some(CONNECT_TIMEOUT)))
    };
    timeouts(&tcp, CONNECT_TIMEOUT).map_err(|_| lost("socket"))?;
    let _ = tcp.set_nodelay(true);
    let (mut ws, _) = tungstenite::client_tls(address, tcp).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => {
            match r.status().as_u16() {
                // An ended session or a wrong key.
                400 | 401 | 403 => End::Refused(
                    "Kite refused the live connection. Log in to Kite again (Data…).".into(),
                ),
                s => lost(&format!("HTTP {s}")),
            }
        }
        tungstenite::HandshakeError::Failure(tungstenite::Error::Tls(_)) => lost("TLS"),
        _ => lost("handshake"),
    })?;
    let tcp = match ws.get_mut() {
        MaybeTlsStream::Plain(s) => &*s,
        MaybeTlsStream::Rustls(s) => &s.sock,
        _ => return Err(lost("TLS")),
    };
    timeouts(tcp, POLL).map_err(|_| lost("socket"))?;
    Ok(ws)
}

fn send(ws: &mut Socket, action: &str, value: serde_json::Value) -> Result<()> {
    let text = serde_json::json!({ "a": action, "v": value }).to_string();
    ws.send(Message::text(text))
        .or_else(|_| err("the connection dropped"))
}

/// Ask for `add` with timestamps (Kite's "full" mode) and drop `gone`.
fn subscribe(ws: &mut Socket, add: &[u32], gone: &[u32]) -> Result<()> {
    if !gone.is_empty() {
        send(ws, "unsubscribe", gone.into())?;
    }
    if !add.is_empty() {
        send(ws, "subscribe", add.into())?;
        send(ws, "mode", serde_json::json!(["full", add]))?;
    }
    Ok(())
}

fn stream(
    ws: &mut Socket,
    tokens: &mut BTreeSet<u32>,
    rx: &Receiver<BTreeSet<u32>>,
    on_event: &dyn Fn(Event),
) -> End {
    let lost = |e: Error| End::Lost(e.0);
    let first: Vec<u32> = tokens.iter().copied().take(MAX_INSTRUMENTS).collect();
    if let Err(e) = subscribe(ws, &first, &[]) {
        return lost(e);
    }
    let mut heard = Instant::now();
    loop {
        match rx.try_recv() {
            Ok(next) => {
                let next: BTreeSet<u32> = next.into_iter().take(MAX_INSTRUMENTS).collect();
                let add: Vec<u32> = next.difference(tokens).copied().collect();
                let gone: Vec<u32> = tokens.difference(&next).copied().collect();
                *tokens = next;
                if let Err(e) = subscribe(ws, &add, &gone) {
                    return lost(e);
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return End::Closed,
        }
        match ws.read() {
            Ok(Message::Binary(b)) => {
                heard = Instant::now();
                let quotes = parse_message(&b);
                if !quotes.is_empty() {
                    on_event(Event::Quotes(quotes));
                }
            }
            Ok(Message::Close(_)) => return End::Lost("Kite closed the connection".into()),
            // Text messages are order updates and broker notices: not for a charting tool.
            Ok(_) => heard = Instant::now(),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return End::Lost("the connection dropped".into()),
        }
        if heard.elapsed() > SILENCE {
            return End::Lost("Kite went quiet".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn packet(token: u32, fields: &[i32]) -> Vec<u8> {
        let mut p = token.to_be_bytes().to_vec();
        for f in fields {
            p.extend(f.to_be_bytes());
        }
        p
    }

    fn message(packets: &[Vec<u8>]) -> Vec<u8> {
        let mut m = (packets.len() as u16).to_be_bytes().to_vec();
        for p in packets {
            m.extend((p.len() as u16).to_be_bytes());
            m.extend(p);
        }
        m
    }

    /// A 184-byte "full" packet: 15 fields after the token, then the market depth.
    fn full(token: u32, last: i32, volume: i32, trade_time: i32) -> Vec<u8> {
        let mut p = packet(
            token,
            &[
                last,
                5,
                145_000,
                volume,
                10,
                20,
                144_000,
                146_000,
                143_000,
                142_000,
                trade_time,
                77,
                0,
                0,
                trade_time + 1,
            ],
        );
        p.resize(184, 0);
        for (at, v) in [(64, 30), (68, last - 5), (124, 40), (128, last + 5)] {
            p[at..at + 4].copy_from_slice(&i32::to_be_bytes(v));
        }
        p
    }

    #[test]
    fn reads_stock_index_and_currency_packets() {
        let index = packet(
            256_265,
            &[
                2_450_055,
                2_460_000,
                2_440_000,
                2_445_000,
                2_430_000,
                20_055,
                1_797_600_000,
            ],
        );
        let ltp = packet(0x1203, &[832_500_000]);
        let q = parse_message(&message(&[
            full(408_065, 145_050, 9_000, 1_797_600_100),
            index,
            ltp,
        ]));
        assert_eq!(q.len(), 3);
        assert_eq!(
            q[0],
            Quote {
                token: 408_065,
                last: 1450.5,
                volume: 9000.0,
                open: 1440.0,
                high: 1460.0,
                low: 1430.0,
                prev_close: 1420.0,
                trade_time: 1_797_600_100,
                time: 1_797_600_101,
                oi: 77.0,
                bids: [[1450.45, 30.0], [0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]],
                asks: [[1450.55, 40.0], [0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]],
            }
        );
        // An index lists high and low before the open, and has no volume.
        assert_eq!(
            (q[1].open, q[1].high, q[1].low),
            (24_450.0, 24_600.0, 24_400.0)
        );
        assert_eq!((q[1].last, q[1].prev_close), (24_500.55, 24_300.0));
        assert_eq!((q[1].volume, q[1].trade_time), (0.0, 1_797_600_000));
        assert_eq!(q[2].last, 83.25);
    }

    #[test]
    fn heartbeats_and_cut_messages_are_harmless() {
        assert!(parse_message(&[0]).is_empty());
        assert!(parse_message(&[]).is_empty());
        let m = message(&[full(1, 100, 1, 1), full(257, 200, 1, 1)]);
        for cut in 0..m.len() {
            assert!(parse_message(&m[..cut]).len() <= 1);
        }
        assert_eq!(parse_message(&m).len(), 2);
    }

    fn accept(l: &TcpListener) -> WebSocket<TcpStream> {
        tungstenite::accept(l.accept().unwrap().0).unwrap()
    }

    fn text(ws: &mut WebSocket<TcpStream>) -> String {
        ws.read().unwrap().into_text().unwrap().to_string()
    }

    fn start(l: &TcpListener, tokens: &[u32]) -> (Ticker, Receiver<Event>) {
        let url = format!("ws://{}/?access_token=hidden", l.local_addr().unwrap());
        let (tx, rx) = channel();
        let t = Ticker::start_with(
            move || Ok(url.clone()),
            tokens.iter().copied().collect(),
            move |e| {
                let _ = tx.send(e);
            },
        );
        (t, rx)
    }

    fn next(rx: &Receiver<Event>) -> Event {
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn subscribes_streams_and_resubscribes_after_a_drop() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (t, rx) = start(&l, &[1, 257]);
        let mut ws = accept(&l);
        assert_eq!(text(&mut ws), r#"{"a":"subscribe","v":[1,257]}"#);
        assert_eq!(text(&mut ws), r#"{"a":"mode","v":["full",[1,257]]}"#);
        assert_eq!(next(&rx), Event::Connected);
        ws.send(Message::text(r#"{"type":"order","data":{}}"#))
            .unwrap();
        ws.send(Message::binary(vec![0u8])).unwrap();
        ws.send(Message::binary(message(&[full(1, 100, 1, 1)])))
            .unwrap();
        // The order update and the heartbeat produce nothing.
        assert!(matches!(next(&rx), Event::Quotes(q) if q.len() == 1 && q[0].last == 1.0));
        // A changed set sends only the difference.
        t.set([257, 513].into());
        assert_eq!(text(&mut ws), r#"{"a":"unsubscribe","v":[1]}"#);
        assert_eq!(text(&mut ws), r#"{"a":"subscribe","v":[513]}"#);
        assert_eq!(text(&mut ws), r#"{"a":"mode","v":["full",[513]]}"#);
        drop(ws);
        let Event::Disconnected { why, retry_secs } = next(&rx) else {
            panic!("expected a disconnect");
        };
        assert_eq!(retry_secs, 1);
        assert!(!why.contains("hidden"));
        let mut ws = accept(&l);
        assert_eq!(text(&mut ws), r#"{"a":"subscribe","v":[257,513]}"#);
        assert_eq!(next(&rx), Event::Connected);
        drop(t);
    }

    #[test]
    fn a_refused_session_stops_without_retrying() {
        use std::io::{Read, Write};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (t, rx) = start(&l, &[1]);
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0; 2048]).unwrap();
        s.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let Event::Stopped(why) = next(&rx) else {
            panic!("expected a stop");
        };
        assert!(why.contains("Log in") && !why.contains("hidden"));
        t.thread.join().unwrap();
    }

    /// Reaches Kite with a made-up key: checks TLS and that a refusal is understood.
    /// `cargo test -p speedycharts-adapters refuses_a_made_up_key -- --ignored`
    #[test]
    #[ignore = "needs the network"]
    fn kite_refuses_a_made_up_key() {
        let r = connect("wss://ws.kite.trade/?api_key=invalid&access_token=invalid");
        match r {
            Err(End::Refused(_)) => {}
            Err(End::Lost(why)) => panic!("{why}"),
            _ => panic!("connected with a made-up key"),
        }
    }
}
