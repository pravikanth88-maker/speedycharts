//! The store against a stand-in server that keeps rows the way ClickHouse's
//! `ReplacingMergeTree` does and answers this crate's own queries. It checks the requests,
//! the binary rows and the store's behaviour; it can't check the SQL itself. For that, run
//! the ignored test against a real server.

use speedycharts_model::{Bars, synthetic};
use speedycharts_store::{BarStore, ParquetBarStore, SeriesKey, SeriesMeta};
use speedycharts_store_clickhouse::{ClickHouseBarStore, copy_all};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

type Name = [String; 3];

#[derive(Default)]
struct Server {
    made: usize,
    /// Per series and time: the version and the five columns, as sent.
    bars: BTreeMap<Name, BTreeMap<i64, (u64, [u8; 40])>>,
    series: BTreeMap<Name, (String, i64)>,
}

fn string(b: &mut &[u8]) -> String {
    let n = b[0] as usize;
    assert!(n < 128);
    let s = String::from_utf8(b[1..=n].to_vec()).unwrap();
    *b = &b[n + 1..];
    s
}

fn number(b: &mut &[u8]) -> i64 {
    let (n, rest) = b.split_first_chunk::<8>().unwrap();
    *b = rest;
    i64::from_le_bytes(*n)
}

fn put(out: &mut Vec<u8>, s: &str) {
    out.push(s.len() as u8);
    out.extend(s.as_bytes());
}

impl Server {
    fn answer(&mut self, q: &HashMap<String, String>, mut body: &[u8]) -> Vec<u8> {
        let query = q["query"].as_str();
        assert_eq!(q["database"], "charts");
        let mut out = Vec::new();
        let this =
            || ["source", "instrument", "timeframe"].map(|k| q[&format!("param_{k}")].clone());
        let limit = |op: &str| {
            query
                .split_once(&format!("time {op} fromUnixTimestamp64Milli(toInt64("))
                .map(|(_, r)| r.split_once(')').unwrap().0.parse::<i64>().unwrap())
        };
        if query.starts_with("CREATE TABLE IF NOT EXISTS") {
            self.made += 1;
        } else if query.contains("system.tables") {
            out.extend((self.made as i64).to_le_bytes());
        } else if query.starts_with("INSERT INTO bars") {
            while !body.is_empty() {
                let name = [(); 3].map(|()| string(&mut body));
                let t = number(&mut body);
                let (cols, rest) = body.split_first_chunk::<40>().unwrap();
                body = rest;
                let v = number(&mut body) as u64;
                let rows = self.bars.entry(name).or_default();
                if rows.get(&t).is_none_or(|old| old.0 <= v) {
                    rows.insert(t, (v, *cols));
                }
            }
        } else if query.starts_with("INSERT INTO series") {
            let name = [(); 3].map(|()| string(&mut body));
            let row = (string(&mut body), number(&mut body));
            self.series.insert(name, row);
        } else if query.starts_with("SELECT count() FROM bars") {
            out.extend((self.bars[&this()].len() as i64).to_le_bytes());
        } else if query.starts_with("SELECT toUnixTimestamp64Milli") {
            let (from, to) = (limit(">="), limit("<="));
            for (t, (_, cols)) in self.bars.get(&this()).into_iter().flatten() {
                if from.is_none_or(|f| *t >= f) && to.is_none_or(|e| *t <= e) {
                    out.extend(t.to_le_bytes());
                    out.extend(cols);
                }
            }
        } else if query.starts_with("SELECT exchange") {
            if let Some((e, o)) = self.series.get(&this()) {
                put(&mut out, e);
                out.extend(o.to_le_bytes());
            }
        } else if query.starts_with("SELECT toString(b.source)") {
            for (name, rows) in &self.bars {
                name.iter().for_each(|s| put(&mut out, s));
                put(&mut out, &self.series[name].0);
                let (first, last) = (rows.keys().next(), rows.keys().last());
                for n in [
                    self.series[name].1,
                    rows.len() as i64,
                    *first.unwrap(),
                    *last.unwrap(),
                ] {
                    out.extend(n.to_le_bytes());
                }
            }
        } else if query.starts_with("DELETE FROM bars") {
            self.bars.remove(&this());
        } else if query.starts_with("DELETE FROM series") {
            self.series.remove(&this());
        } else {
            panic!("a query the stand-in doesn't know: {query}");
        }
        out
    }
}

fn decode(s: &str) -> String {
    let (mut out, mut b) = (Vec::new(), s.bytes());
    while let Some(c) = b.next() {
        out.push(match c {
            b'+' => b' ',
            b'%' => {
                let hex = [b.next().unwrap(), b.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            c => c,
        });
    }
    String::from_utf8(out).unwrap()
}

/// Start the stand-in; returns its address. It accepts one password.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/charts", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut server = Server::default();
        for c in listener.incoming() {
            let mut c = BufReader::new(c.unwrap());
            let mut line = String::new();
            c.read_line(&mut line).unwrap();
            let target = line.split(' ').nth(1).unwrap().to_string();
            let (mut length, mut allowed) = (0, false);
            loop {
                let mut h = String::new();
                c.read_line(&mut h).unwrap();
                let Some((k, v)) = h.trim().split_once(": ") else {
                    break;
                };
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => length = v.parse().unwrap(),
                    "x-clickhouse-key" => allowed = v == "right",
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            c.read_exact(&mut body).unwrap();
            let q = target.split_once('?').unwrap().1;
            let q = q
                .split('&')
                .map(|p| p.split_once('=').unwrap())
                .map(|(k, v)| (decode(k), decode(v)))
                .collect();
            let (status, out) = if allowed {
                ("200 OK", server.answer(&q, &body))
            } else {
                (
                    "403 Forbidden",
                    b"Code: 516. Authentication failed\nmore".to_vec(),
                )
            };
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                out.len()
            );
            c.get_mut()
                .write_all(&[head.as_bytes(), &out].concat())
                .unwrap();
        }
    });
    url
}

fn same(a: &Bars, b: &Bars) {
    assert_eq!(a.time, b.time);
    assert_eq!((&a.open, &a.high, &a.low), (&b.open, &b.high, &b.low));
    assert_eq!((&a.close, &a.volume), (&b.close, &b.volume));
}

/// What every bar store must do.
fn exercise(store: &dyn BarStore) {
    let meta = SeriesMeta {
        exchange: "NSE".into(),
        utc_offset_secs: 19_800,
    };
    // Quotes and spaces must not end up in the SQL.
    let key = SeriesKey::new("test-speedycharts", "M&M's 50% {x}", "1d");
    let other = SeriesKey::new("test-speedycharts", "OTHER", "1d");
    let bars = synthetic::daily(1200, 100.0, 7);
    assert!(store.meta(&key).is_err());
    assert!(store.read(&key, None, None).unwrap().is_empty());

    assert_eq!(store.write(&key, &meta, &bars).unwrap(), 1200);
    assert_eq!(
        store.write(&other, &SeriesMeta::default(), &bars).unwrap(),
        1200
    );
    same(&store.read(&key, None, None).unwrap(), &bars);
    assert_eq!(store.meta(&key).unwrap(), meta);
    let part = store.read(&key, Some(bars.time[10]), Some(bars.time[19]));
    assert_eq!(part.unwrap().time, bars.time[10..20]);

    // A bar written again replaces the old one; new ones are added.
    let t = bars.time[1199];
    let mut more = Bars::default();
    more.push(t, 1.0, 2.0, 0.5, 1.5, 10.0);
    more.push(t + 86_400, 1.5, 3.0, 1.0, 2.0, 20.0);
    assert_eq!(store.write(&key, &meta, &more).unwrap(), 1201);
    let end = store.read(&key, Some(t), None).unwrap();
    same(&end, &more);

    let list = store.list().unwrap();
    let s = list.iter().find(|s| s.key == key).unwrap();
    assert_eq!((s.bars, s.first, s.last), (1201, bars.time[0], t + 86_400));
    assert_eq!(s.meta, meta);

    store.delete(&key).unwrap();
    assert!(store.read(&key, None, None).unwrap().is_empty());
    assert!(!store.list().unwrap().iter().any(|s| s.key == key));
    assert_eq!(store.read(&other, None, None).unwrap().len(), 1200);
    store.delete(&other).unwrap();
}

#[test]
fn behaves_like_the_parquet_store() {
    let dir = std::env::temp_dir().join(format!("speedycharts-ch-{}", std::process::id()));
    let parquet = ParquetBarStore::new(&dir);
    exercise(&parquet);
    exercise(&ClickHouseBarStore::new(&serve(), "me", "right").unwrap());

    // And one copies into the other.
    let bars = synthetic::daily(50, 10.0, 1);
    let key = SeriesKey::new("nse", "NIFTY 50", "1d");
    parquet.write(&key, &SeriesMeta::default(), &bars).unwrap();
    let clickhouse = ClickHouseBarStore::new(&serve(), "me", "right").unwrap();
    assert!(clickhouse.list().unwrap().is_empty());
    assert_eq!(copy_all(&parquet, &clickhouse, |_, _| {}).unwrap(), (1, 50));
    same(&clickhouse.read(&key, None, None).unwrap(), &bars);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn errors_say_what_went_wrong_without_the_password() {
    let store = ClickHouseBarStore::new(&serve(), "me", "wrong-password").unwrap();
    let e = store.list().unwrap_err().to_string();
    assert!(
        e.contains("Authentication failed") && !e.contains("wrong-password"),
        "{e}"
    );
    let with_password = ClickHouseBarStore::new("http://me:secret@localhost:8123/x", "", "");
    let e = with_password.err().unwrap().to_string();
    assert!(
        e.contains("CLICKHOUSE_PASSWORD") && !e.contains("secret"),
        "{e}"
    );
    assert!(ClickHouseBarStore::new("localhost:8123", "", "").is_err());
}

/// Needs `SPEEDYCHARTS_CLICKHOUSE` (use a database made for the test), `CLICKHOUSE_USER` and
/// `CLICKHOUSE_PASSWORD`. It makes the tables, and removes its own rows afterwards.
#[test]
#[ignore = "needs a ClickHouse server"]
fn a_real_server() {
    let url = std::env::var("SPEEDYCHARTS_CLICKHOUSE").unwrap();
    exercise(&ClickHouseBarStore::from_env(&url).unwrap());
}
