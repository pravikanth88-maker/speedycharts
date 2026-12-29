use super::*;
use serde_json::json;
use speedycharts_store::ParquetBarStore;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn t(s: &str) -> i64 {
    parse_time(s, 0).unwrap()
}

fn api(url: &str) -> Api {
    Api {
        id: "mine".into(),
        name: "Mine".into(),
        url: url.into(),
        timeframes: ["1m", "1h", "1d", "1w", "1M"]
            .map(|tf| Timeframe {
                tf: tf.into(),
                name: tf.into(),
                ..Default::default()
            })
            .into(),
        per_minute: 60_000,
        ..Default::default()
    }
}

fn bars(v: Value, tf: &str) -> Bars {
    parse(&api("https://x.test/{symbol}"), &v, tf).unwrap().bars
}

/// A server that answers each request with what `f` makes of its path and headers.
fn serve(f: impl Fn(&str, &str) -> (u16, String, String) + Send + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut path, mut head, mut line) = (String::new(), String::new(), String::new());
            while r.read_line(&mut line).unwrap_or(0) > 2 {
                if path.is_empty() {
                    path = line.split(' ').nth(1).unwrap_or("").into();
                }
                head.push_str(&line);
                line.clear();
            }
            let (code, extra, body) = f(&path, &head);
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

#[test]
fn finds_a_list_of_objects() {
    let v = json!({"meta": {"symbol": "A"}, "values": [
        {"datetime": "2026-12-28", "open": "2", "high": "4", "low": "1", "close": "3", "volume": "1,000"},
        {"datetime": "2026-12-24", "open": "1", "high": "2", "low": "1", "close": "2", "volume": "5"}]});
    let b = bars(v, "1d");
    assert_eq!(b.time, [t("2026-12-24"), t("2026-12-28")]);
    assert_eq!((b.close[1], b.volume[1]), (3.0, 1000.0));
}

#[test]
fn finds_short_names_and_skips_other_columns() {
    let v = json!({"status": "OK", "results": [
        {"v": 10, "vw": 2.5, "o": 2, "c": 3, "h": 4, "l": 1, "t": 1_798_434_000_000i64, "n": 7}]});
    let f = detect(&v).unwrap();
    assert_eq!((f.rows.as_str(), f.time.as_str()), ("results", "t"));
    let b = bars(v, "1h");
    assert_eq!(
        (b.time[0], b.open[0], b.volume[0]),
        (1_798_434_000, 2.0, 10.0)
    );
}

#[test]
fn prefers_plain_prices_to_adjusted_ones() {
    let v = json!([{"date": "2026-12-15T00:00:00.000Z", "adjClose": 1, "adjHigh": 1, "adjLow": 1,
        "adjOpen": 1, "adjVolume": 1, "close": 6, "high": 7, "low": 4, "open": 5, "volume": 9}]);
    let b = bars(v, "1d");
    assert_eq!((b.open[0], b.close[0], b.volume[0]), (5.0, 6.0, 9.0));
}

#[test]
fn finds_an_object_keyed_by_date() {
    let v = json!({"Meta Data": {"3. Last Refreshed": "2026-12-28"}, "Time Series (Daily)": {
        "2026-12-28": {"1. open": "283.01", "2. high": "284.59", "3. low": "281.21", "4. close": "281.79", "5. volume": "22"},
        "2026-12-24": {"1. open": "281.59", "2. high": "285.77", "3. low": "280.98", "4. close": "284.53", "5. volume": "17"}}});
    assert_eq!(detect(&v).unwrap().time, "*");
    let b = bars(v, "1d");
    assert_eq!(b.close, [284.53, 281.79]);
}

#[test]
fn finds_columns_deeper_than_their_times() {
    let v = json!({"chart": {"result": [{"meta": {"gmtoffset": 19800},
        "timestamp": [1_796_096_700, 1_796_183_100, 1_796_269_500],
        "indicators": {"quote": [{"open": [1.0, null, 3.0], "high": [2.0, null, 4.0],
            "low": [1.0, null, 2.0], "close": [2.0, null, 3.0], "volume": [5, null, 6]}]}}]}});
    let f = detect(&v).unwrap();
    assert_eq!(f.rows, "chart/result/0");
    assert_eq!(f.open, "indicators/quote/0/open");
    // The day without a trade is left out.
    assert_eq!(bars(v, "1d").time, [t("2026-12-01"), t("2026-12-03")]);
}

#[test]
fn finds_lists_in_either_order() {
    // open, high, low, close
    let a = json!([
        [1_798_434_000, 10, 15, 8, 12, 5],
        [1_798_437_600, 12, 14, 9, 10, 6]
    ]);
    let b = bars(a, "1h");
    assert_eq!(
        (b.open[0], b.high[0], b.low[0], b.close[0]),
        (10.0, 15.0, 8.0, 12.0)
    );
    // low, high, open, close
    let a =
        json!({"candles": [[1_798_434_000, 8, 15, 10, 12, 5], [1_798_437_600, 9, 14, 12, 10, 6]]});
    let b = bars(a, "1h");
    assert_eq!(
        (b.open[0], b.high[0], b.low[0], b.close[0]),
        (10.0, 15.0, 8.0, 12.0)
    );
}

#[test]
fn reads_csv_with_a_split_time() {
    let v = read(b"Date;Time;Open;High;Low;Close;Vol\n2026-12-28;09:15;1;3;1;2;50\n2026-12-28;10:15;2;4;2;3;60\n").unwrap();
    let a = Api {
        utc_offset_secs: 19_800,
        ..api("https://x.test/{symbol}")
    };
    let b = parse(&a, &v, "1h").unwrap().bars;
    assert_eq!(
        b.time,
        [t("2026-12-28T03:45:00Z"), t("2026-12-28T04:45:00Z")]
    );
    assert_eq!(b.volume, [50.0, 60.0]);
}

#[test]
fn is_not_fooled_by_other_answers() {
    for v in [
        json!({"code": 401, "message": "bad key", "status": "error"}),
        json!([]),
        json!({"values": []}),
        json!([[1, 2, 3, 4, 5]]),
        json!([{"open": 1, "high": 2, "low": 1, "close": 2}]),
    ] {
        assert!(detect(&v).is_none(), "{v}");
    }
    assert!(read(b"<html>Sign in</html>").is_err());
    assert!(read(b"").is_err());
}

#[test]
fn says_when_columns_are_mixed_up() {
    let a = Api {
        fields: Some(Fields {
            time: "t".into(),
            open: "o".into(),
            high: "l".into(),
            low: "h".into(),
            close: "c".into(),
            ..Default::default()
        }),
        ..api("https://x.test/{symbol}")
    };
    let v = json!([{"t": 1_798_434_000, "o": 2, "h": 4, "l": 1, "c": 3}]);
    let e = parse(&a, &v, "1h").err().unwrap();
    assert!(e.0.contains("mixed up"), "{e}");
}

#[test]
fn daily_bars_keep_the_exchange_date() {
    let ny = -18_000;
    // Midnight UTC, New York's midnight in winter and in summer, and its opening.
    for (s, day) in [
        ("2026-12-28T00:00:00Z", "2026-12-28"),
        ("2026-12-28T05:00:00Z", "2026-12-28"),
        ("2026-07-01T04:00:00Z", "2026-07-01"),
        ("2026-12-28T14:30:00Z", "2026-12-28"),
    ] {
        assert_eq!(trading_day(t(s), ny), t(day), "{s}");
    }
    // India's midnight is the evening before in UTC.
    assert_eq!(
        trading_day(t("2026-12-27T18:30:00Z"), 19_800),
        t("2026-12-28")
    );
}

#[test]
fn a_last_price_is_not_a_bar() {
    let row = |s: &str, v: i64| json!({"t": s, "o": 1, "h": 2, "l": 1, "c": 2, "v": v});
    let quote = |s: &str| json!({"t": s, "o": 2, "h": 2, "l": 2, "c": 2, "v": 0});
    // An hourly series ends with a price half an hour later.
    let v = json!([
        row("2026-12-28T19:30:00Z", 5),
        row("2026-12-28T20:30:00Z", 5),
        quote("2026-12-28T21:00:00Z")
    ]);
    assert_eq!(bars(v, "1h").len(), 2);
    let v = json!([
        row("2026-12-28T20:59:00Z", 5),
        quote("2026-12-28T21:00:00Z")
    ]);
    assert_eq!(bars(v, "1m").len(), 1);
    // The newest day comes on top of its month and its week.
    let v = json!([
        row("2026-11-01T04:00:00Z", 5),
        row("2026-12-01T05:00:00Z", 9),
        quote("2026-12-31T21:00:01Z")
    ]);
    let b = bars(v, "1M");
    assert_eq!(b.time, [t("2026-11-01"), t("2026-12-01")]);
    assert_eq!(b.volume[1], 9.0);
    let v = json!([
        row("2026-12-21T05:00:00Z", 5),
        row("2026-12-28T05:00:00Z", 7),
        quote("2026-12-31T21:00:01Z")
    ]);
    assert_eq!(bars(v, "1w").time, [t("2026-12-21"), t("2026-12-28")]);
}

#[test]
fn addresses_are_checked() {
    let bad = |url: &str| api(url).check().unwrap_err().0;
    assert!(bad("http://example.com/{symbol}").contains("https"));
    assert!(bad("example.com/{symbol}").contains("https"));
    assert!(bad("https://{symbol}/x").contains("placeholder"));
    assert!(bad("https://me:{key}@example.com/{symbol}").contains("placeholder"));
    assert!(bad("https://example.com/").contains("{symbol}"));
    assert!(bad("https://example.com/{symbol}?k={token}").contains("{token}"));
    assert!(bad("https://example.com/{symbol").contains("no }"));
    assert!(bad("file:///c:/{symbol}").contains("https"));
    assert_eq!(
        api("https://example.com/{symbol}?k={key}").check().unwrap(),
        "https://example.com"
    );
    assert!(api("http://127.0.0.1:9/{symbol}").check().is_ok());
    for id in ["", "kite", "nse", "a/b", "../x"] {
        let a = Api {
            id: id.into(),
            ..api("https://example.com/{symbol}")
        };
        assert!(a.check().is_err(), "{id}");
    }
}

#[test]
fn values_cannot_change_the_address() {
    let a = api("https://example.com/v1/{symbol}/{interval}?from={from}&to={to}&k={key}");
    let u = a
        .address(
            "../A B/{key}&k=1",
            "1/day",
            "s+e/c",
            d("2026-12-01"),
            d("2026-12-02"),
        )
        .unwrap();
    assert_eq!(
        u.as_str(),
        "https://example.com/v1/..%2FA%20B%2F%7Bkey%7D%26k%3D1/1/day?from=2026-12-01&to=2026-12-02&k=s%2Be%2Fc"
    );
}

#[test]
fn dates_are_written_as_asked() {
    let q = |dates| {
        let a = Api {
            dates,
            ..api("https://e.test/{symbol}?{from}_{to}")
        };
        let u = a.address("A", "", "", d("2026-12-01"), d("2026-12-01"));
        u.unwrap().query().unwrap().to_string()
    };
    assert_eq!(q(Dates::Date), "2026-12-01_2026-12-01");
    assert_eq!(
        q(Dates::Datetime),
        "2026-12-01%2000%3A00%3A00_2026-12-01%2023%3A59%3A59"
    );
    assert_eq!(q(Dates::Seconds), "1796083200_1796169599");
    assert_eq!(q(Dates::Millis), "1796083200000_1796169599999");
}

#[test]
fn windows_cover_every_day_once() {
    let w = windows(d("2026-12-01"), d("2026-12-10"), 4);
    let want = [
        ("2026-12-07", "2026-12-10"),
        ("2026-12-03", "2026-12-06"),
        ("2026-12-01", "2026-12-02"),
    ];
    assert_eq!(w, want.map(|(a, b)| (d(a), d(b))));
    assert_eq!(windows(d("2000-01-01"), d("2026-12-10"), 0).len(), 1);
}

const SECRET: &str = "s3cret/key";

#[test]
fn the_key_is_never_shown() {
    let base = serve(|path, head| {
        // An API that repeats the request in its complaint.
        let body = json!({"message": format!("bad request {path} {head}")}).to_string();
        (401, String::new(), body)
    });
    let mut a = api(&format!("{base}/{{symbol}}?k={{key}}"));
    a.headers = vec![("X-Key".into(), "{key}".into())];
    let r = try_out(&a, Some(SECRET), "A", "1d", d("2026-12-29")).unwrap();
    let why = r.problem.unwrap();
    assert!(why.contains("bad request"), "{why}");
    assert!(why.contains("•••"), "{why}");
    let shown = format!("{why}{}", r.answer);
    assert!(
        !shown.contains(SECRET) && !shown.contains(&percent(SECRET)),
        "{shown}"
    );

    // No server at all: the error must not show the address it tried.
    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let a = api(&format!("http://{free}/{{symbol}}?k={{key}}"));
    let why = try_out(&a, Some(SECRET), "A", "1d", d("2026-12-29"))
        .unwrap()
        .problem
        .unwrap();
    assert!(!why.contains("s3cret"), "{why}");
}

#[test]
fn the_key_does_not_follow_a_redirect_elsewhere() {
    let seen = Arc::new(Mutex::new(0));
    let count = seen.clone();
    let other = serve(move |_, _| {
        *count.lock().unwrap() += 1;
        (200, String::new(), "[]".into())
    });
    let base = serve(move |_, _| (302, format!("Location: {other}/x\r\n"), String::new()));
    let mut a = api(&format!("{base}/{{symbol}}"));
    a.headers = vec![("X-Key".into(), "{key}".into())];
    let why = try_out(&a, Some(SECRET), "A", "1d", d("2026-12-29"))
        .unwrap()
        .problem
        .unwrap();
    assert!(why.contains("sends requests on"), "{why}");
    assert_eq!(*seen.lock().unwrap(), 0);
}

/// One daily bar per date asked for, from 2026-12-10 on.
fn daily(path: &str) -> (u16, String, String) {
    let q = |n: &str| {
        d(path
            .split(&format!("{n}="))
            .nth(1)
            .unwrap()
            .get(..10)
            .unwrap())
    };
    let (from, to) = (q("from").max(d("2026-12-10")), q("to"));
    let rows: Vec<Value> = from
        .iter_days()
        .take_while(|x| *x <= to)
        .map(|x| json!({"date": x.to_string(), "open": 1, "high": 3, "low": 1, "close": 2, "volume": 4}))
        .collect();
    if rows.is_empty() {
        return (404, String::new(), json!({"error": "no data"}).to_string());
    }
    (200, String::new(), json!({"rows": rows}).to_string())
}

fn go(store: &dyn BarStore, a: &Api, span: Span, today: &str) -> Result<Fetched> {
    fetch_into(
        store,
        a,
        "abc",
        "1d",
        span,
        d(today),
        &|| false,
        &mut |_| {},
    )
}

#[test]
fn fetches_in_parts_and_updates() {
    let dir = tempfile::tempdir().unwrap();
    let store = ParquetBarStore::new(dir.path());
    let base = serve(|p, _| daily(p));
    let mut a = api(&format!("{base}/{{symbol}}?from={{from}}&to={{to}}"));
    a.timeframes[2].days = 4;
    a.uppercase = true;
    a.exchange = "XX".into();

    // The API starts later than asked: what there is, and why it is not more.
    let r = go(&store, &a, Span::From(d("2026-11-01")), "2026-12-20").unwrap();
    assert_eq!((r.fetched, r.total, r.symbol.as_str()), (11, 11, "ABC"));
    let note = r.note.unwrap();
    assert!(
        note.contains("2026-12-09") || note.contains("no data"),
        "{note}"
    );
    let key = SeriesKey::new("mine", "ABC", "1d");
    assert_eq!(store.meta(&key).unwrap().exchange, "XX");

    // An update starts with the newest stored bar.
    let r = go(&store, &a, Span::Update, "2026-12-29").unwrap();
    assert_eq!((r.fetched, r.total), (10, 20));
    let b = store.read(&key, None, None).unwrap();
    assert!(b.time.windows(2).all(|w| w[1] - w[0] == DAY));
}

#[test]
fn a_broken_update_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = ParquetBarStore::new(dir.path());
    // The newest part works, the one before it doesn't.
    let base = serve(|p, _| {
        if p.contains("to=2026-12-29") || p.contains("to=2026-12-12") {
            daily(p)
        } else {
            (400, String::new(), json!({"message": "no"}).to_string())
        }
    });
    let mut a = api(&format!("{base}/{{symbol}}?from={{from}}&to={{to}}"));
    go(&store, &a, Span::From(d("2026-12-10")), "2026-12-12").unwrap();
    a.timeframes[2].days = 4;
    assert!(go(&store, &a, Span::Update, "2026-12-29").is_err());
    let b = store
        .read(&SeriesKey::new("mine", "abc", "1d"), None, None)
        .unwrap();
    assert_eq!(b.len(), 3);
}

#[test]
fn stopping_ends_a_wait() {
    let base = serve(|_, _| (429, "Retry-After: 100\r\n".into(), String::new()));
    let a = api(&format!("{base}/{{symbol}}"));
    let dir = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let e = fetch_into(
        &ParquetBarStore::new(dir.path()),
        &a,
        "A",
        "1d",
        Span::From(d("2026-12-01")),
        d("2026-12-29"),
        &|| start.elapsed() > StdDuration::from_millis(400),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(e.0, "stopped");
    assert!(start.elapsed() < StdDuration::from_secs(5));
}

fn presets() -> Vec<(Api, String)> {
    let all: Vec<Value> =
        serde_json::from_str(include_str!("../../../../packages/app/src/apiPresets.json")).unwrap();
    all.into_iter()
        .map(|p| {
            let symbol = p["symbols"].as_str().unwrap().split(',').next().unwrap();
            (
                serde_json::from_value(p["api"].clone()).unwrap(),
                symbol.into(),
            )
        })
        .collect()
}

#[test]
fn the_ready_made_apis_are_valid() {
    let all = presets();
    assert!(all.len() >= 5);
    for (a, _) in all {
        a.check().unwrap_or_else(|e| panic!("{}: {e}", a.name));
        assert_eq!(a.needs_key(), a.id != "yahoo", "{}", a.name);
    }
}

/// Asks the real sites: `cargo test -p speedycharts-adapters live_apis -- --ignored --nocapture`.
/// Only those that answer without a key, or have a public demo key for one symbol.
#[test]
#[ignore = "uses the network"]
fn live_apis() {
    let today = Utc::now().date_naive();
    std::thread::scope(|threads| {
        for (a, _) in presets() {
            let symbol = match a.id.as_str() {
                "yahoo" => "RELIANCE.NS",
                "twelve-data" => "AAPL",
                "alpha-vantage" => "IBM",
                "eodhd" => "MCD.US",
                _ => continue,
            };
            threads.spawn(move || {
                for tf in &a.timeframes {
                    let r = try_out(&a, Some("demo"), symbol, &tf.tf, today).unwrap();
                    println!(
                        "{} {symbol} {}: {} bars, {} {:?} {:?}",
                        a.name,
                        tf.tf,
                        r.bars,
                        r.exchange,
                        r.problem,
                        r.sample.last()
                    );
                    assert!(r.bars > 0);
                }
            });
        }
    });
}
