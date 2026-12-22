//! Zerodha Kite Connect v3 (https://kite.trade/docs/connect/v3/): the user's own API
//! key and secret, the broker's daily login, the instrument list and historical candles.
//!
//! The API key, secret and the day's access token are kept in the OS keychain
//! ([`crate::secrets`]) and never logged. Requests are spaced to stay under Kite's
//! limit of 3 a second for historical data.

use crate::{Batch, Error, IST, Result, USER_AGENT, err, secrets};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use speedycharts_model::Bars;
use speedycharts_store::{BarStore, SeriesKey, SeriesMeta};
use std::collections::BTreeMap;
use std::time::{Duration as StdDuration, Instant};

const API: &str = "https://api.kite.trade";
const MIN_INTERVAL: StdDuration = StdDuration::from_millis(350);

/// The redirect URL most setups register for their Kite app; the user can change it.
pub const DEFAULT_REDIRECT: &str = "http://127.0.0.1:8765/kite/callback";

/// The Kite login page for `api_key`. `state` comes back on the redirect.
pub fn login_url(api_key: &str, state: &str) -> String {
    let rp = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("state", state)
        .finish();
    let mut u = url::Url::parse("https://kite.zerodha.com/connect/login").unwrap();
    u.query_pairs_mut()
        .append_pair("v", "3")
        .append_pair("api_key", api_key)
        .append_pair("redirect_params", &rp);
    u.to_string()
}

/// The session saved after a login.
#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub user_id: String,
    #[serde(default)]
    pub user_name: String,
    /// When the login happened (UTC seconds).
    pub logged_in_at: i64,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("user_id", &self.user_id)
            .field("logged_in_at", &self.logged_in_at)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Kite sessions end at 06:00 IST the next morning.
    pub fn expired_at(&self, now: i64) -> bool {
        // The latest 06:00 IST at or before now.
        let six = 6 * 3600;
        let local = now + IST;
        let last_six = local - (local - six).rem_euclid(86_400) - IST;
        self.logged_in_at < last_six
    }
}

/// Where the Kite setup stands, for the app to show.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Status {
    pub has_keys: bool,
    pub logged_in: bool,
    pub user_id: String,
    pub user_name: String,
    pub logged_in_at: i64,
}

pub fn status() -> Result<Status> {
    let has_keys = secrets::get(secrets::KITE_API_KEY)?.is_some()
        && secrets::get(secrets::KITE_API_SECRET)?.is_some();
    let mut s = Status {
        has_keys,
        ..Default::default()
    };
    if let Some(sess) = saved_session()? {
        s.logged_in = !sess.expired_at(Utc::now().timestamp());
        s.user_id = sess.user_id;
        s.user_name = sess.user_name;
        s.logged_in_at = sess.logged_in_at;
    }
    Ok(s)
}

pub fn save_keys(api_key: &str, api_secret: &str) -> Result<()> {
    let (k, s) = (api_key.trim(), api_secret.trim());
    if k.is_empty()
        || s.is_empty()
        || !k
            .chars()
            .chain(s.chars())
            .all(|c| c.is_ascii_alphanumeric())
    {
        return err(
            "the API key and secret are letters and digits, as shown on developers.kite.trade",
        );
    }
    secrets::set(secrets::KITE_API_KEY, k)?;
    secrets::set(secrets::KITE_API_SECRET, s)?;
    // A session belongs to the old key.
    secrets::delete(secrets::KITE_SESSION)
}

/// Forget the session (and the keys too, when `keys`).
pub fn logout(keys: bool) -> Result<()> {
    secrets::delete(secrets::KITE_SESSION)?;
    if keys {
        secrets::delete(secrets::KITE_API_KEY)?;
        secrets::delete(secrets::KITE_API_SECRET)?;
    }
    Ok(())
}

fn saved_session() -> Result<Option<Session>> {
    Ok(secrets::get(secrets::KITE_SESSION)?.and_then(|s| serde_json::from_str(&s).ok()))
}

/// The full login: open Kite's page in the browser, wait for its redirect to
/// `redirect_url`, exchange the request token for the day's session and keep it in the
/// keychain.
pub fn login(redirect_url: &str, cancelled: &dyn Fn() -> bool) -> Result<Session> {
    let api_key = secrets::get(secrets::KITE_API_KEY)?
        .ok_or_else(|| Error("add your Kite API key and secret first".into()))?;
    let api_secret = secrets::get(secrets::KITE_API_SECRET)?
        .ok_or_else(|| Error("add your Kite API key and secret first".into()))?;
    let state = crate::login::random_state();
    crate::login::open_browser(&login_url(&api_key, &state))?;
    let r = crate::login::wait_for_redirect(
        redirect_url,
        StdDuration::from_secs(15 * 60),
        cancelled,
        &|r| {
            r.get("status") == Some("success")
                && r.get("request_token").is_some_and(|t| !t.is_empty())
                && r.get("state").is_none_or(|s| s == state)
        },
    )?;
    let token = r.get("request_token").unwrap_or_default();
    let sess = create_session(&api_key, &api_secret, token)?;
    secrets::set(secrets::KITE_SESSION, &serde_json::to_string(&sess)?)?;
    Ok(sess)
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: Option<T>,
    message: Option<String>,
    error_type: Option<String>,
}

fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(StdDuration::from_secs(60))
        .user_agent(USER_AGENT)
        .build()?)
}

/// The session ended or was revoked: the user must log in again.
pub const EXPIRED: &str = "Your Kite session has ended. Log in to Kite again.";

fn check(resp: reqwest::blocking::Response) -> Result<Vec<u8>> {
    let status = resp.status();
    let body = resp.bytes()?.to_vec();
    if status.is_success() {
        return Ok(body);
    }
    let env: Option<Envelope<serde_json::Value>> = serde_json::from_slice(&body).ok();
    let (kind, msg) = env
        .map(|e| {
            (
                e.error_type.unwrap_or_default(),
                e.message.unwrap_or_default(),
            )
        })
        .unwrap_or_default();
    if status.as_u16() == 403 || kind == "TokenException" {
        let _ = secrets::delete(secrets::KITE_SESSION);
        return err(EXPIRED);
    }
    err(format!("Kite error {status} {kind}: {msg}"))
}

pub fn checksum(api_key: &str, request_token: &str, api_secret: &str) -> String {
    hex::encode(Sha256::digest(
        format!("{api_key}{request_token}{api_secret}").as_bytes(),
    ))
}

fn create_session(api_key: &str, api_secret: &str, request_token: &str) -> Result<Session> {
    let sum = checksum(api_key, request_token, api_secret);
    let resp = http()?
        .post(format!("{API}/session/token"))
        .header("X-Kite-Version", "3")
        .form(&[
            ("api_key", api_key),
            ("request_token", request_token),
            ("checksum", &sum),
        ])
        .send()?;
    #[derive(Deserialize)]
    struct S {
        access_token: String,
        user_id: String,
        #[serde(default)]
        user_name: String,
    }
    let env: Envelope<S> = serde_json::from_slice(&check(resp)?)?;
    let s = env
        .data
        .ok_or_else(|| Error("Kite's session reply had no data".into()))?;
    Ok(Session {
        access_token: s.access_token,
        user_id: s.user_id,
        user_name: s.user_name,
        logged_in_at: Utc::now().timestamp(),
    })
}

/// One row of Kite's instrument list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Instrument {
    pub token: u32,
    pub symbol: String,
    pub name: String,
    pub exchange: String,
    /// EQ, FUT, CE, PE (indices are EQ in the INDICES segment).
    pub kind: String,
    pub segment: String,
    pub expiry: Option<NaiveDate>,
    /// Options only; 0 otherwise.
    pub strike: f64,
    pub tick_size: f64,
    pub lot_size: u32,
}

/// Parse Kite's instrument CSV.
pub fn parse_instruments(csv: &[u8]) -> Result<Vec<Instrument>> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(csv);
    let h: Vec<String> = rdr.headers()?.iter().map(|s| s.to_string()).collect();
    let col = |n: &str| {
        h.iter()
            .position(|x| x == n)
            .ok_or_else(|| Error(format!("Kite's instrument list has no {n} column")))
    };
    let (tok, sym, name, exch, kind, seg, exp, tick, lot) = (
        col("instrument_token")?,
        col("tradingsymbol")?,
        col("name")?,
        col("exchange")?,
        col("instrument_type")?,
        col("segment")?,
        col("expiry")?,
        col("tick_size")?,
        col("lot_size")?,
    );
    let strike = h.iter().position(|x| x == "strike");
    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec?;
        let g = |i: usize| rec.get(i).unwrap_or("");
        let Ok(token) = g(tok).parse() else { continue };
        out.push(Instrument {
            token,
            symbol: g(sym).to_string(),
            name: g(name).to_string(),
            exchange: g(exch).to_string(),
            kind: g(kind).to_string(),
            segment: g(seg).to_string(),
            expiry: NaiveDate::parse_from_str(g(exp), "%Y-%m-%d").ok(),
            strike: strike.map_or(0.0, |i| g(i).parse().unwrap_or(0.0)),
            tick_size: g(tick).parse().unwrap_or(0.0),
            lot_size: g(lot).parse().unwrap_or(0),
        });
    }
    Ok(out)
}

/// Instruments matching a search, best first: exact symbol, then prefix, then the
/// symbol or name containing it. Options only when the query asks for them (CE/PE).
pub fn search<'a>(list: &'a [Instrument], query: &str, limit: usize) -> Vec<&'a Instrument> {
    let q = query.trim().to_ascii_uppercase();
    if q.is_empty() {
        return Vec::new();
    }
    let (exch, q) = match q.split_once(':') {
        Some((e, s)) => (Some(e.to_string()), s.to_string()),
        None => (None, q),
    };
    // An option symbol has a strike before CE/PE ("RELIANCE" ends in CE too).
    let wants_options =
        (q.ends_with("CE") || q.ends_with("PE")) && q.chars().any(|c| c.is_ascii_digit());
    let mut hits: Vec<(u8, usize, &Instrument)> = list
        .iter()
        .filter(|i| exch.as_deref().is_none_or(|e| i.exchange == e))
        .filter(|i| wants_options || !matches!(i.kind.as_str(), "CE" | "PE"))
        .filter_map(|i| {
            let rank = if i.symbol == q {
                0
            } else if i.symbol.starts_with(&q) {
                1
            } else if i.name.to_ascii_uppercase().starts_with(&q) {
                2
            } else if i.symbol.contains(&q) || i.name.to_ascii_uppercase().contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, i.symbol.len(), i))
        })
        .collect();
    // NSE before BSE, cash before futures, nearer expiry first.
    let exch_rank = |e: &str| match e {
        "NSE" => 0,
        "NFO" => 1,
        "MCX" => 2,
        "BSE" => 3,
        _ => 4,
    };
    hits.sort_by(|a, b| {
        (a.0, exch_rank(&a.2.exchange), a.2.expiry, a.1, &a.2.symbol).cmp(&(
            b.0,
            exch_rank(&b.2.exchange),
            b.2.expiry,
            b.1,
            &b.2.symbol,
        ))
    });
    hits.into_iter().take(limit).map(|h| h.2).collect()
}

/// Kite's candle intervals, our timeframe name, and the most days one request covers.
pub const INTERVALS: &[(&str, &str, i64)] = &[
    ("minute", "1m", 60),
    ("3minute", "3m", 100),
    ("5minute", "5m", 100),
    ("10minute", "10m", 100),
    ("15minute", "15m", 200),
    ("30minute", "30m", 200),
    ("60minute", "1h", 400),
    ("day", "1d", 2000),
];

pub fn interval(timeframe: &str) -> Option<(&'static str, &'static str, i64)> {
    INTERVALS
        .iter()
        .copied()
        .find(|(k, tf, _)| *tf == timeframe || *k == timeframe)
}

/// Kite's candle reply: `[["2026-12-17T09:15:00+0530", o, h, l, c, v], ...]`.
/// Daily candles are stamped at 00:00 UTC of their date, like the other daily importers.
pub fn parse_candles(body: &[u8], daily: bool) -> Result<Bars> {
    #[derive(Deserialize)]
    struct Data {
        candles: Vec<Vec<serde_json::Value>>,
    }
    let env: Envelope<Data> = serde_json::from_slice(body)?;
    let mut out = Bars::default();
    for c in env.data.map(|d| d.candles).unwrap_or_default() {
        let ts = c.first().and_then(|v| v.as_str()).unwrap_or("");
        let Ok(t) = DateTime::<FixedOffset>::parse_from_str(ts, "%Y-%m-%dT%H:%M:%S%z") else {
            return err(format!("bad candle time '{ts}'"));
        };
        let n = |i: usize| c.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let time = if daily {
            crate::day_time(t.date_naive())
        } else {
            t.timestamp()
        };
        out.push(time, n(1), n(2), n(3), n(4), n(5));
    }
    Ok(out)
}

/// Wait until the next request may go out. Kite's limit is per user, so every client in
/// the process shares the spacing.
fn wait_turn() {
    static NEXT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let at = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        let at = next.map_or_else(Instant::now, |t| t.max(Instant::now()));
        *next = Some(at + MIN_INTERVAL);
        at
    };
    std::thread::sleep(at.saturating_duration_since(Instant::now()));
}

/// A logged-in client.
pub struct Client {
    http: reqwest::blocking::Client,
    api_key: String,
    access_token: String,
}

impl Client {
    /// The client for today's session, or an error asking the user to log in.
    pub fn from_keychain() -> Result<Self> {
        let api_key = secrets::get(secrets::KITE_API_KEY)?
            .ok_or_else(|| Error("add your Kite API key and secret first".into()))?;
        let sess = saved_session()?.ok_or_else(|| Error("Log in to Kite first.".into()))?;
        if sess.expired_at(Utc::now().timestamp()) {
            return err(EXPIRED);
        }
        Ok(Self {
            http: http()?,
            api_key,
            access_token: sess.access_token,
        })
    }

    fn get(&mut self, path: &str, query: &[(&str, String)]) -> Result<Vec<u8>> {
        let mut attempt = 0u64;
        loop {
            attempt += 1;
            wait_turn();
            let r = self
                .http
                .get(format!("{API}{path}"))
                .header("X-Kite-Version", "3")
                .header(
                    "Authorization",
                    format!("token {}:{}", self.api_key, self.access_token),
                )
                .query(query)
                .send();
            let wait = match r {
                Ok(resp) if resp.status().as_u16() == 429 => 2 * attempt,
                Ok(resp) if resp.status().is_server_error() => 3 * attempt,
                Ok(resp) => return check(resp),
                Err(_) if attempt < 4 => 3 * attempt,
                Err(e) => return Err(e.into()),
            };
            if attempt >= 5 {
                return err(format!("Kite {path}: still failing after {attempt} tries"));
            }
            std::thread::sleep(StdDuration::from_secs(wait));
        }
    }

    /// Today's instrument list (about 100,000 rows, most of them options).
    pub fn instruments(&mut self) -> Result<Vec<Instrument>> {
        let body = self.get("/instruments", &[])?;
        let csv = if body.starts_with(&[0x1f, 0x8b]) {
            use std::io::Read;
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut out)?;
            out
        } else {
            body
        };
        parse_instruments(&csv)
    }

    /// Quotes of up to a few thousand instruments (`EXCHANGE:SYMBOL`), 500 a request.
    /// Instruments Kite does not know are missing from the answer.
    pub fn quotes(&mut self, keys: &[String]) -> Result<BTreeMap<String, OptionQuote>> {
        let mut out = BTreeMap::new();
        for part in keys.chunks(500) {
            let q: Vec<(&str, String)> = part.iter().map(|k| ("i", k.clone())).collect();
            out.extend(parse_quotes(&self.get("/quote", &q)?)?);
        }
        Ok(out)
    }

    /// Candles for `from..=to` (IST dates), fetched in windows Kite allows.
    pub fn history(
        &mut self,
        token: u32,
        timeframe: &str,
        from: NaiveDate,
        to: NaiveDate,
        progress: &mut dyn FnMut(NaiveDate, NaiveDate),
    ) -> Result<Bars> {
        let Some((kite_iv, tf, max_days)) = interval(timeframe) else {
            return err(format!("Kite has no {timeframe} candles"));
        };
        let mut all = Bars::default();
        let mut start = from;
        while start <= to {
            let end = (start + Duration::days(max_days - 1)).min(to);
            progress(start, end);
            let body = self.get(
                &format!("/instruments/historical/{token}/{kite_iv}"),
                &[
                    ("from", format!("{start} 00:00:00")),
                    ("to", format!("{end} 23:59:59")),
                ],
            )?;
            let b = parse_candles(&body, tf == "1d")?;
            for i in 0..b.len() {
                all.push(
                    b.time[i],
                    b.open[i],
                    b.high[i],
                    b.low[i],
                    b.close[i],
                    b.volume[i],
                );
            }
            start = end + Duration::days(1);
        }
        Ok(crate::sorted_unique(all))
    }
}

/// The latest quote of one instrument. Zero: none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionQuote {
    pub last: f64,
    pub bid: f64,
    pub ask: f64,
    pub volume: f64,
    pub oi: f64,
}

pub fn parse_quotes(body: &[u8]) -> Result<BTreeMap<String, OptionQuote>> {
    let v: serde_json::Value = serde_json::from_slice(body)?;
    let data = v["data"]
        .as_object()
        .ok_or_else(|| Error("Kite sent no quotes".into()))?;
    Ok(data
        .iter()
        .map(|(k, q)| {
            let n = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0);
            let quote = OptionQuote {
                last: n(&q["last_price"]),
                bid: n(&q["depth"]["buy"][0]["price"]),
                ask: n(&q["depth"]["sell"][0]["price"]),
                volume: n(&q["volume"]),
                oi: n(&q["oi"]),
            };
            (k.clone(), quote)
        })
        .collect())
}

/// The name Kite's option list uses for a chart symbol ("NIFTY 50" trades as "NIFTY").
pub fn option_root(symbol: &str) -> &str {
    match symbol {
        "NIFTY 50" => "NIFTY",
        "NIFTY BANK" => "BANKNIFTY",
        "NIFTY FIN SERVICE" => "FINNIFTY",
        "NIFTY MID SELECT" => "MIDCPNIFTY",
        "NIFTY NEXT 50" => "NIFTYNXT50",
        s => s,
    }
}

/// The options of an underlying that have not expired, all expiries.
fn options<'a>(
    list: &'a [Instrument],
    symbol: &str,
    today: NaiveDate,
) -> impl Iterator<Item = &'a Instrument> {
    let root = option_root(symbol).to_string();
    list.iter().filter(move |i| {
        matches!(i.kind.as_str(), "CE" | "PE")
            && i.name == root
            && i.expiry.is_some_and(|e| e >= today)
    })
}

/// Expiries with options on `symbol`, nearest first.
pub fn expiries(list: &[Instrument], symbol: &str, today: NaiveDate) -> Vec<NaiveDate> {
    let mut e: Vec<NaiveDate> = options(list, symbol, today)
        .filter_map(|i| i.expiry)
        .collect();
    e.sort();
    e.dedup();
    e
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainQuote {
    pub strike: f64,
    pub call: bool,
    #[serde(flatten)]
    pub quote: OptionQuote,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionChain {
    pub underlying: String,
    pub expiry: NaiveDate,
    /// Units per lot.
    pub lot: u32,
    pub spot: f64,
    /// Last price of the future of the same expiry, if there is one.
    pub future: Option<f64>,
    /// When it was fetched, UTC seconds.
    pub as_of: i64,
    pub quotes: Vec<ChainQuote>,
}

/// The live chain of one expiry. `exchange` is where the underlying itself trades.
pub fn option_chain(
    client: &mut Client,
    list: &[Instrument],
    exchange: &str,
    symbol: &str,
    expiry: NaiveDate,
) -> Result<OptionChain> {
    let root = option_root(symbol);
    let legs: Vec<&Instrument> = options(list, symbol, expiry)
        .filter(|i| i.expiry == Some(expiry))
        .collect();
    let Some(first) = legs.first() else {
        return err(format!("Kite has no {root} options expiring on {expiry}"));
    };
    let key = |i: &Instrument| format!("{}:{}", i.exchange, i.symbol);
    let spot_key = format!("{exchange}:{symbol}");
    let future = list
        .iter()
        .find(|i| i.kind == "FUT" && i.name == root && i.expiry == Some(expiry));
    let mut keys: Vec<String> = legs.iter().map(|i| key(i)).collect();
    keys.push(spot_key.clone());
    keys.extend(future.map(key));
    let q = client.quotes(&keys)?;
    let future = future.and_then(|i| q.get(&key(i))).map(|q| q.last);
    let future = future.filter(|&p| p > 0.0);
    let spot = q
        .get(&spot_key)
        .map(|q| q.last)
        .filter(|&p| p > 0.0)
        .or(future)
        .ok_or_else(|| Error(format!("Kite has no price for {spot_key}")))?;
    Ok(OptionChain {
        underlying: symbol.to_string(),
        expiry,
        lot: first.lot_size,
        spot,
        future,
        as_of: Utc::now().timestamp(),
        quotes: legs
            .iter()
            .filter_map(|i| {
                Some(ChainQuote {
                    strike: i.strike,
                    call: i.kind == "CE",
                    quote: *q.get(&key(i))?,
                })
            })
            .collect(),
    })
}

/// Fetch an instrument's candles and merge them into the store as
/// `kite/<symbol>/<timeframe>`. Returns the series' bar count afterwards.
pub fn fetch_into(
    store: &dyn BarStore,
    client: &mut Client,
    inst: &Instrument,
    timeframe: &str,
    from: NaiveDate,
    to: NaiveDate,
    progress: &mut dyn FnMut(NaiveDate, NaiveDate),
) -> Result<(usize, usize)> {
    let bars = client.history(inst.token, timeframe, from, to, progress)?;
    let fetched = bars.len();
    let tf = interval(timeframe).map_or(timeframe, |i| i.1);
    let meta = SeriesMeta {
        exchange: inst.exchange.clone(),
        utc_offset_secs: IST,
    };
    let mut batch = Batch::default();
    batch.series.insert(inst.symbol.clone(), bars);
    batch.write(store, "kite", tf, &meta)?;
    let total = store
        .read(&SeriesKey::new("kite", &inst.symbol, tf), None, None)?
        .len();
    Ok((fetched, total))
}

/// Bring a stored Kite series up to now: fetch from the day of its newest bar (which may
/// have been stored half-finished) to today, and store the finished ones. Returns every
/// bar fetched, the one still forming included.
pub fn catch_up(
    store: &dyn BarStore,
    client: &mut Client,
    inst: &Instrument,
    timeframe: &str,
    today: NaiveDate,
) -> Result<Bars> {
    let tf = interval(timeframe)
        .ok_or_else(|| Error(format!("Kite has no {timeframe} candles")))?
        .1;
    let key = SeriesKey::new("kite", &inst.symbol, tf);
    // A month back is enough to find the newest bar of a series in use; older ones
    // need the whole read.
    let recent = crate::day_time(today) - 30 * 86_400;
    let mut stored = store.read(&key, Some(recent), None)?;
    if stored.is_empty() {
        stored = store.read(&key, None, None)?;
    }
    let from = catch_up_from(stored.time.last().copied(), today)
        .ok_or_else(|| Error(format!("no stored {tf} bars for {}", inst.symbol)))?;
    let bars = client.history(inst.token, tf, from, today, &mut |_, _| {})?;
    let done = finished(&bars, tf, Utc::now().timestamp());
    if !done.is_empty() {
        let meta = SeriesMeta {
            exchange: inst.exchange.clone(),
            utc_offset_secs: IST,
        };
        store.write(&key, &meta, &done)?;
    }
    Ok(bars)
}

/// The bars whose time is over at `now` (a day is over at midnight IST).
fn finished(b: &Bars, timeframe: &str, now: i64) -> Bars {
    let secs = match timeframe {
        // Stamped 00:00 UTC of an IST date.
        "1d" => 86_400 - IST,
        "1h" => 3600,
        m => m.trim_end_matches('m').parse::<i64>().unwrap_or(1) * 60,
    };
    let mut out = Bars::default();
    for i in (0..b.len()).filter(|&i| b.time[i] + secs <= now) {
        out.push(
            b.time[i],
            b.open[i],
            b.high[i],
            b.low[i],
            b.close[i],
            b.volume[i],
        );
    }
    out
}

/// The first date to fetch again: the IST date of the newest stored bar.
fn catch_up_from(last: Option<i64>, today: NaiveDate) -> Option<NaiveDate> {
    let d = DateTime::<Utc>::from_timestamp(last? + IST, 0)?.date_naive();
    Some(d.min(today))
}

/// The WebSocket address for live quotes. It carries the day's access token, so it is
/// never logged or shown.
pub(crate) fn ticker_url() -> Result<String> {
    let c = Client::from_keychain()?;
    let mut u = url::Url::parse("wss://ws.kite.trade/").unwrap();
    u.query_pairs_mut()
        .append_pair("api_key", &c.api_key)
        .append_pair("access_token", &c.access_token);
    Ok(u.to_string())
}

/// The instrument a saved Kite reply belongs to, from its file name
/// `EXCHANGE_SYMBOL_YYYYMMDD_YYYYMMDD_<fetched>.json.gz`. Such names have `&`
/// and spaces turned into `_`: index names (NIFTY ...) get their spaces back
/// and other symbols their `&` (`M_M` is `M&M`).
pub fn archive_name(file: &str) -> Option<(String, String)> {
    let stem = file.strip_suffix(".gz").unwrap_or(file);
    let stem = stem.strip_suffix(".json").unwrap_or(stem);
    let parts: Vec<&str> = stem.split('_').collect();
    // Exchange, at least one symbol part, two dates and the fetch time.
    if parts.len() < 5 {
        return None;
    }
    let n = parts.len();
    let date = |p: &str| p.len() == 8 && p.bytes().all(|b| b.is_ascii_digit());
    if !date(parts[n - 3]) || !date(parts[n - 2]) {
        return None;
    }
    let exchange = parts[0].to_string();
    let sym = &parts[1..n - 3];
    let symbol = if sym[0] == "NIFTY" || sym[0] == "SENSEX" || sym[0] == "INDIA" {
        sym.join(" ")
    } else {
        sym.join("&")
    };
    Some((exchange, symbol))
}

/// What [`import_archive`] did.
#[derive(Debug, Default)]
pub struct ArchiveImport {
    pub instruments: usize,
    pub files: usize,
    pub bars: usize,
    /// (file, why) for files that could not be read.
    pub errors: Vec<(String, String)>,
}

/// Import saved Kite candle replies (`.json` or `.json.gz`, named as
/// [`archive_name`] reads) as `kite/<symbol>/<timeframe>`, one write per
/// instrument, several instruments at a time.
pub fn import_archive(
    store: &(dyn BarStore + Sync),
    files: &[std::path::PathBuf],
    timeframe: &str,
    progress: &(dyn Fn(usize, usize, &str, usize) + Sync),
) -> ArchiveImport {
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mut groups: BTreeMap<(String, String), Vec<&std::path::PathBuf>> = BTreeMap::new();
    let mut out = ArchiveImport::default();
    for f in files {
        let name = f
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        match archive_name(&name) {
            Some(k) => groups.entry(k).or_default().push(f),
            None => out
                .errors
                .push((name, "not a Kite archive file name".into())),
        }
    }
    let groups: Vec<_> = groups.into_iter().collect();
    let total = groups.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let shared = Mutex::new(out);
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(((exchange, symbol), paths)) = groups.get(i) else {
                        break;
                    };
                    let mut all = Bars::default();
                    let mut errs = Vec::new();
                    for p in paths {
                        let read = || -> std::result::Result<Bars, String> {
                            let raw = std::fs::read(p).map_err(|e| e.to_string())?;
                            let body = if p.extension().is_some_and(|e| e == "gz") {
                                let mut v = Vec::new();
                                flate2::read::GzDecoder::new(&raw[..])
                                    .read_to_end(&mut v)
                                    .map_err(|e| e.to_string())?;
                                v
                            } else {
                                raw
                            };
                            parse_candles(&body, timeframe == "1d").map_err(|e| e.0)
                        };
                        match read() {
                            Ok(b) => {
                                for k in 0..b.len() {
                                    all.push(
                                        b.time[k],
                                        b.open[k],
                                        b.high[k],
                                        b.low[k],
                                        b.close[k],
                                        b.volume[k],
                                    );
                                }
                            }
                            Err(e) => errs.push((p.display().to_string(), e)),
                        }
                    }
                    let meta = SeriesMeta {
                        exchange: exchange.clone(),
                        utc_offset_secs: IST,
                    };
                    let all = crate::sorted_unique(all);
                    let n = all.len();
                    if n > 0
                        && let Err(e) =
                            store.write(&SeriesKey::new("kite", symbol, timeframe), &meta, &all)
                    {
                        errs.push((symbol.clone(), e.to_string()));
                    }
                    {
                        let mut o = shared.lock().unwrap();
                        o.instruments += 1;
                        o.files += paths.len();
                        o.bars += n;
                        o.errors.extend(errs);
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress(d, total, symbol, n);
                }
            });
        }
    });
    shared.into_inner().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_names() {
        let n = |s: &str| archive_name(s).map(|(e, s)| format!("{e}:{s}"));
        assert_eq!(
            n("NSE_RELIANCE_20251104_20260102_20261219T010242257.json.gz").as_deref(),
            Some("NSE:RELIANCE")
        );
        assert_eq!(
            n("NSE_NIFTY_BANK_20251104_20260102_20261219T010242257.json.gz").as_deref(),
            Some("NSE:NIFTY BANK")
        );
        assert_eq!(
            n("NSE_M_MFIN_20251104_20260102_20261219T010242257.json.gz").as_deref(),
            Some("NSE:M&MFIN")
        );
        assert_eq!(
            n("NSE_BAJAJ-AUTO_20251104_20260102_x.json.gz").as_deref(),
            Some("NSE:BAJAJ-AUTO")
        );
        assert_eq!(n("notes.txt"), None);
    }

    #[test]
    fn imports_an_archive_once_per_instrument() {
        let dir = tempfile::tempdir().unwrap();
        let body = br#"{"status":"success","data":{"candles":[
            ["2026-12-17T09:15:00+0530",100,101,99.5,100.5,1200],
            ["2026-12-17T09:16:00+0530",100.5,102,100,101.5,800]]}}"#;
        let mut files = Vec::new();
        for name in [
            "NSE_M_M_20261201_20261217_a.json.gz",
            "NSE_M_M_20261217_20261218_b.json.gz",
        ] {
            let p = dir.path().join(name);
            let mut gz = flate2::write::GzEncoder::new(
                std::fs::File::create(&p).unwrap(),
                flate2::Compression::fast(),
            );
            std::io::Write::write_all(&mut gz, body).unwrap();
            gz.finish().unwrap();
            files.push(p);
        }
        let store = speedycharts_store::ParquetBarStore::new(dir.path().join("store"));
        let r = import_archive(&store, &files, "1m", &|_, _, _, _| {});
        assert_eq!(
            (r.instruments, r.files, r.bars, r.errors.len()),
            (1, 2, 2, 0)
        );
        let b = store
            .read(&SeriesKey::new("kite", "M&M", "1m"), None, None)
            .unwrap();
        assert_eq!(b.len(), 2);
        assert_eq!(b.time[0], 1_797_479_100); // 2026-12-17 03:45 UTC
    }

    #[test]
    fn login_url_carries_state() {
        let u = login_url("abc", "s1");
        assert!(u.starts_with(
            "https://kite.zerodha.com/connect/login?v=3&api_key=abc&redirect_params=state%3Ds1"
        ));
    }

    #[test]
    fn checksum_is_sha256_of_key_token_secret() {
        // sha256("abc")
        assert_eq!(
            checksum("a", "b", "c"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sessions_end_at_six_ist() {
        let day = crate::day_time(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap());
        let at = |h: i64, m: i64| day + h * 3600 + m * 60 - IST; // IST wall clock
        let s = Session {
            access_token: String::new(),
            user_id: String::new(),
            user_name: String::new(),
            logged_in_at: at(8, 30),
        };
        assert!(!s.expired_at(at(23, 0)));
        assert!(!s.expired_at(at(24 + 5, 59)));
        assert!(s.expired_at(at(24 + 6, 0)));
        // Logged in at 01:00: ends at 06:00 the same day.
        let early = Session {
            logged_in_at: at(1, 0),
            ..s.clone()
        };
        assert!(!early.expired_at(at(5, 0)));
        assert!(early.expired_at(at(7, 0)));
        assert!(!format!("{s:?}").contains("access_token"));
    }

    #[test]
    fn candles() {
        let body = br#"{"status":"success","data":{"candles":[
            ["2026-12-17T09:15:00+0530",100,101,99.5,100.5,1200],
            ["2026-12-17T09:16:00+0530",100.5,102,100,101.5,800]]}}"#;
        let b = parse_candles(body, false).unwrap();
        assert_eq!(b.len(), 2);
        // 09:15 IST = 03:45 UTC.
        assert_eq!(b.time[0] % 86_400, 3 * 3600 + 45 * 60);
        let d = br#"{"status":"success","data":{"candles":[["2026-12-17T00:00:00+0530",1,2,0.5,1.5,10]]}}"#;
        let b = parse_candles(d, true).unwrap();
        assert_eq!(
            b.time[0],
            crate::day_time(NaiveDate::from_ymd_opt(2026, 12, 17).unwrap())
        );
    }

    #[test]
    fn instruments_and_search() {
        let csv = b"instrument_token,exchange_token,tradingsymbol,name,last_price,expiry,strike,tick_size,lot_size,instrument_type,segment,exchange\n\
738561,2885,RELIANCE,RELIANCE INDUSTRIES,0,,0,0.1,1,EQ,NSE,NSE\n\
128083204,500325,RELIANCE,RELIANCE INDUSTRIES,0,,0,0.05,1,EQ,BSE,BSE\n\
256265,1001,NIFTY 50,NIFTY 50,0,,0,0,0,EQ,INDICES,NSE\n\
13238786,51714,RELIANCE26DECFUT,RELIANCE,0,2026-12-29,0,0.1,500,FUT,NFO-FUT,NFO\n\
13240066,51719,RELIANCE26DEC1300CE,RELIANCE,0,2026-12-29,1300,0.05,500,CE,NFO-OPT,NFO\n";
        let list = parse_instruments(csv).unwrap();
        assert_eq!(list.len(), 5);
        assert_eq!(list[3].expiry, NaiveDate::from_ymd_opt(2026, 12, 29));
        let s: Vec<_> = search(&list, "reliance", 10)
            .iter()
            .map(|i| format!("{}:{}", i.exchange, i.symbol))
            .collect();
        assert_eq!(s, ["NSE:RELIANCE", "BSE:RELIANCE", "NFO:RELIANCE26DECFUT"]);
        assert_eq!(search(&list, "nifty", 5)[0].symbol, "NIFTY 50");
        assert_eq!(search(&list, "BSE:RELIANCE", 5).len(), 1);
        assert_eq!(search(&list, "RELIANCE26DEC1300CE", 5).len(), 1);
    }

    #[test]
    fn option_lists_and_quotes() {
        let csv = b"instrument_token,exchange_token,tradingsymbol,name,last_price,expiry,strike,tick_size,lot_size,instrument_type,segment,exchange\n\
1,1,NIFTY26DEC24000CE,NIFTY,0,2026-12-29,24000,0.05,65,CE,NFO-OPT,NFO\n\
2,1,NIFTY26DEC24000PE,NIFTY,0,2026-12-29,24000,0.05,65,PE,NFO-OPT,NFO\n\
3,1,NIFTY27JAN24000PE,NIFTY,0,2027-01-26,24000,0.05,65,PE,NFO-OPT,NFO\n\
4,1,NIFTY26DECFUT,NIFTY,0,2026-12-29,0,0.05,65,FUT,NFO-FUT,NFO\n\
5,1,BANKNIFTY26DEC50000PE,BANKNIFTY,0,2026-12-29,50000,0.05,30,PE,NFO-OPT,NFO\n";
        let list = parse_instruments(csv).unwrap();
        assert_eq!(list[0].strike, 24_000.0);
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let e = expiries(&list, "NIFTY 50", d("2026-12-22"));
        assert_eq!(e, [d("2026-12-29"), d("2027-01-26")]);
        assert_eq!(expiries(&list, "NIFTY 50", d("2026-12-30")).len(), 1);
        assert!(expiries(&list, "RELIANCE", d("2026-12-22")).is_empty());

        let q = parse_quotes(
            br#"{"status":"success","data":{"NFO:A":{"last_price":101.5,"volume":10,"oi":650,
            "depth":{"buy":[{"price":101.4,"quantity":5,"orders":1}],"sell":[{"price":101.6,"quantity":5,"orders":1}]}},
            "NSE:NIFTY 50":{"last_price":24010.2}}}"#,
        )
        .unwrap();
        let a = q["NFO:A"];
        assert_eq!(
            (a.last, a.bid, a.ask, a.volume, a.oi),
            (101.5, 101.4, 101.6, 10.0, 650.0)
        );
        assert_eq!(q["NSE:NIFTY 50"].bid, 0.0);
        assert!(parse_quotes(b"{}").is_err());
    }

    #[test]
    fn catch_up_starts_on_the_day_of_the_newest_bar() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let today = d("2026-12-22");
        // 2026-12-18 15:29 IST, and a daily bar stamped 00:00 UTC of its date.
        let minute = crate::day_time(d("2026-12-18")) + 15 * 3600 + 29 * 60 - IST;
        assert_eq!(catch_up_from(Some(minute), today), Some(d("2026-12-18")));
        let daily = crate::day_time(d("2026-12-18"));
        assert_eq!(catch_up_from(Some(daily), today), Some(d("2026-12-18")));
        assert_eq!(catch_up_from(None, today), None);
    }

    #[test]
    fn only_finished_bars_are_stored() {
        let mut b = Bars::default();
        for t in [0, 300, 600] {
            b.push(t, 1.0, 1.0, 1.0, 1.0, 1.0);
        }
        assert_eq!(finished(&b, "5m", 899).time, vec![0, 300]);
        assert_eq!(finished(&b, "5m", 900).time, vec![0, 300, 600]);
        // A daily bar is over at midnight IST, 18:30 UTC.
        let mut d = Bars::default();
        d.push(0, 1.0, 1.0, 1.0, 1.0, 1.0);
        assert!(finished(&d, "1d", 86_400 - IST - 1).is_empty());
        assert_eq!(finished(&d, "1d", 86_400 - IST).len(), 1);
    }
}
