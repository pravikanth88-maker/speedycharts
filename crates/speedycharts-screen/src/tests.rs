use super::*;
use speedycharts_store::{ParquetBarStore, SeriesMeta};

const DAY: i64 = 86_400;
/// Monday 2026-01-05, 00:00 UTC.
const T0: i64 = 1_767_571_200;

fn daily(closes: &[f64], first: i64) -> Bars {
    let mut b = Bars::default();
    for (i, &c) in closes.iter().enumerate() {
        b.push(
            T0 + (first + i as i64) * DAY,
            c,
            c * 1.01,
            c * 0.99,
            c,
            100.0,
        );
    }
    b
}

struct World {
    _dir: tempfile::TempDir,
    store: ParquetBarStore,
    series: Vec<Series>,
}

fn world(list: &[(&str, Bars, bool)]) -> World {
    let dir = tempfile::tempdir().unwrap();
    let store = ParquetBarStore::new(dir.path());
    let meta = SeriesMeta {
        exchange: "NSE".into(),
        utc_offset_secs: 0,
    };
    let series = list
        .iter()
        .map(|(name, b, adjust)| {
            store
                .write(&SeriesKey::new("t", name, "1d"), &meta, b)
                .unwrap();
            Series {
                id: format!("id {name}"),
                source: "t".into(),
                instrument: name.to_string(),
                timeframe: "1d".into(),
                exchange: "NSE".into(),
                utc_offset_secs: 0,
                last: *b.time.last().unwrap(),
                adjust: *adjust,
            }
        })
        .collect();
    World {
        _dir: dir,
        store,
        series,
    }
}

fn ask(w: &World, condition: &str, show: &str) -> Request {
    Request {
        condition: condition.into(),
        show: show.into(),
        timeframe: "1d".into(),
        series: w.series.clone(),
        symbols: Vec::new(),
        include_old: false,
    }
}

fn run(w: &World, r: &Request) -> Result<Outcome, String> {
    screen(&w.store, r, &|| false, &mut |_, _| {})
}

fn ids(o: &Outcome) -> Vec<&str> {
    o.matches.iter().map(|m| m.id.as_str()).collect()
}

/// A long rise, then a fall of `drop` a day over the last ten days.
fn dip(drop: f64) -> Vec<f64> {
    let mut v: Vec<f64> = (0..300).map(|i| 100.0 + i as f64).collect();
    for _ in 0..10 {
        v.push(v.last().unwrap() - drop);
    }
    v
}

#[test]
fn rsi_below_30_and_above_the_200_day_average() {
    let falling: Vec<f64> = (0..310).map(|i| 500.0 - i as f64).collect();
    let w = world(&[
        ("DIP", daily(&dip(8.0), 0), false), // oversold, still above its average
        ("CRASH", daily(&dip(25.0), 0), false), // oversold, below it
        ("RISING", daily(&dip(-1.0), 0), false), // above it, not oversold
        ("FALLING", daily(&falling, 0), false),
        ("YOUNG", daily(&dip(8.0)[200..], 200), false), // 110 bars: no 200-day average
    ]);
    let r = ask(
        &w,
        "rsi(close, 14) < 30 and close > sma(close, 200)",
        "rsi(close, 14); sma(close, 200)",
    );
    let o = run(&w, &r).unwrap();
    assert_eq!(ids(&o), ["id DIP"]);
    assert_eq!((o.tested, o.unknown, o.old, o.failed), (4, 1, 0, 0));
    let m = &o.matches[0];
    // 399 less ten falls of 8; the average of the last 200 closes, by hand.
    let v = dip(8.0);
    let mean = v[v.len() - 200..].iter().sum::<f64>() / 200.0;
    assert_eq!(m.close, 319.0);
    assert!((m.change.unwrap() - (319.0 / 327.0 - 1.0) * 100.0).abs() < 1e-9);
    assert!((m.values[1].unwrap() - mean).abs() < 1e-9);
    // Wilder: every gain so far was 1, so ten falls of 8 leave 1·k against 8·(1 - k).
    let k = (13.0f64 / 14.0).powi(10);
    let rsi = 100.0 - 100.0 / (1.0 + k / (8.0 * (1.0 - k)));
    assert!((m.values[0].unwrap() - rsi).abs() < 1e-9);
    assert_eq!(o.names.len(), 2);
}

#[test]
fn a_split_is_not_a_crash_when_adjusted() {
    let mut v = dip(-1.0);
    let n = v.len();
    v[n - 5..].iter_mut().for_each(|c| *c /= 2.0);
    let w = world(&[("RAW", daily(&v, 0), false), ("ADJ", daily(&v, 0), true)]);
    let o = run(&w, &ask(&w, "close < sma(close, 50)", "sma(volume, 200)")).unwrap();
    assert_eq!(ids(&o), ["id RAW"]);
    let o = run(&w, &ask(&w, "close > sma(close, 50)", "")).unwrap();
    assert_eq!(ids(&o), ["id ADJ"]);
}

#[test]
fn two_splits_scale_everything_before_them() {
    let mut b = daily(&[1000.0, 1010.0, 505.0, 500.0, 100.0, 101.0], 0);
    bars::adjust_splits(&mut b);
    let round = |v: &[f64]| v.iter().map(|x| x.round()).collect::<Vec<_>>();
    assert_eq!(round(&b.close), [100.0, 101.0, 101.0, 100.0, 100.0, 101.0]);
    assert_eq!(
        round(&b.volume),
        [1000.0, 1000.0, 500.0, 500.0, 100.0, 100.0]
    );
    let mut crash = daily(&[100.0, 80.0, 79.0], 0);
    bars::adjust_splits(&mut crash);
    assert_eq!(crash.close, [100.0, 80.0, 79.0]);
}

#[test]
fn weeks_months_and_sessions() {
    // 40 days from a Monday, 5 January.
    let b = daily(&(1..=40).map(f64::from).collect::<Vec<_>>(), 0);
    let w = bars::resample(&b, "1w", 19_800, "NSE").unwrap();
    assert_eq!(w.close, [7.0, 14.0, 21.0, 28.0, 35.0, 40.0]);
    assert_eq!(
        (w.open[1], w.volume[0], w.time[1] - w.time[0]),
        (8.0, 700.0, 7 * DAY)
    );
    let m = bars::resample(&b, "1M", 19_800, "NSE").unwrap();
    assert_eq!(m.time, [T0 - 4 * DAY, T0 + 27 * DAY]);
    assert_eq!(m.close, [27.0, 40.0]);
    // Hours count from 09:15 in Mumbai, from midnight elsewhere.
    let mut b = Bars::default();
    let open = T0 + 9 * 3600 + 15 * 60 - 19_800;
    for i in 0..5 {
        b.push(open + i * 1800, 1.0, 1.0, 1.0, i as f64, 1.0);
    }
    let h = bars::resample(&b, "1h", 19_800, "NSE").unwrap();
    assert_eq!(h.time, [open, open + 3600, open + 7200]);
    assert_eq!(h.close, [1.0, 3.0, 4.0]);
    let h = bars::resample(&b, "1h", 0, "").unwrap();
    assert_eq!(h.time[0], T0 + 3 * 3600);
    assert_eq!(bars::seconds("1M"), Some(2_630_016));
    assert!(bars::resample(&b, "x", 0, "").is_none());
}

#[test]
fn old_series_are_left_out_unless_asked_for() {
    let w = world(&[
        ("NEW", daily(&[1.0, 2.0], 40), false),
        ("GONE", daily(&[1.0, 2.0], 0), false),
    ]);
    let mut r = ask(&w, "close > open[1]", "");
    let o = run(&w, &r).unwrap();
    assert_eq!((ids(&o), o.old), (vec!["id NEW"], 1));
    r.include_old = true;
    assert_eq!(run(&w, &r).unwrap().matches.len(), 2);
}

#[test]
fn against_another_symbol() {
    let w = world(&[
        ("INDEX", daily(&[100.0, 101.0], 0), false),
        ("STRONG", daily(&[10.0, 12.0], 0), false),
        ("WEAK", daily(&[10.0, 9.0], 0), false),
    ]);
    let mut r = ask(&w, "roc(close, 1) > roc(\"My Index\", 1)", "");
    assert!(run(&w, &r).unwrap_err().contains("My Index"));
    r.symbols = vec![Series {
        id: "My Index".into(),
        ..w.series[0].clone()
    }];
    assert_eq!(ids(&run(&w, &r).unwrap()), ["id STRONG"]);
}

#[test]
fn what_is_not_a_condition_is_refused() {
    let w = world(&[("A", daily(&[1.0, 2.0], 0), false)]);
    let err = |c: &str, s: &str| run(&w, &ask(&w, c, s)).unwrap_err();
    assert!(err("close", "").contains("not a yes or no"));
    assert!(err("close > 1; close > 2", "").contains("one test"));
    assert!(err("close >", "").contains("character"));
    assert!(err("close > 1", "open; high; low; close").contains("At most 3"));
}

#[test]
fn stops_when_told_and_reports_what_it_cannot_read() {
    let mut w = world(&[("A", daily(&[1.0, 2.0], 0), false)]);
    let r = ask(&w, "close > 1", "");
    let o = screen(&w.store, &r, &|| true, &mut |_, _| {}).unwrap();
    assert!(o.stopped && o.matches.is_empty());
    let file = w._dir.path().join("t/A/1d/2026.parquet");
    std::fs::write(file, "damaged").unwrap();
    w.series[0].id = "A".into();
    let o = run(&w, &r).unwrap();
    assert_eq!((o.failed, o.tested), (1, 0));
    assert!(o.error.unwrap().starts_with("A: "));
}
