//! Any HTTP API that returns candles, described by the user: an address with
//! placeholders, an optional key, and which of the API's intervals is which timeframe.
//! Bars are written to the store under the API's id.
//!
//! The answer may be JSON or CSV. Its layout is found by itself ([`detect`]): a list of
//! objects, a list of lists, one list per column, or an object keyed by date. When that
//! fails, [`Fields`] says where things are.
//!
//! The key lives in the OS keychain together with the site it was given for, and is sent
//! to no other: not after the address is edited, and not when the site redirects. It is
//! taken out of every message shown.
//!
//! Prices are stored as the API has them, adjusted for splits or not.

use crate::{Batch, Error, Result, USER_AGENT, day_time, err, secrets, sorted_unique};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use speedycharts_model::Bars;
use speedycharts_store::import::{epoch_to_secs, parse_time};
use speedycharts_store::{BarStore, SeriesKey, SeriesMeta};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration as StdDuration, Instant};
use url::Url;

const DAY: i64 = 86_400;
/// Larger answers are refused.
const MAX_BODY: u64 = 64 << 20;
/// More requests than this for one fetch is a mistake in the settings.
const MAX_REQUESTS: usize = 1_000;
/// Sources the app fills itself: an API must not write into them.
const RESERVED: &[&str] = &[
    "kite", "nse", "nse-fo", "mcx", "binance", "recorded", "dev", "live",
];

/// An API, as the user describes it. Holds no key.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Api {
    /// The name its series are stored under.
    pub id: String,
    pub name: String,
    /// The address, with `{symbol}`, `{interval}`, `{from}`, `{to}` and `{key}`.
    pub url: String,
    /// Extra headers; values may use `{key}`.
    pub headers: Vec<(String, String)>,
    pub timeframes: Vec<Timeframe>,
    pub dates: Dates,
    /// Where the bars are in the answer. None: found by itself.
    pub fields: Option<Fields>,
    pub exchange: String,
    /// The exchange's clock, seconds east of UTC, for times without a zone.
    pub utc_offset_secs: i64,
    /// The most requests a minute; 0 when the API names no limit.
    pub per_minute: u32,
    /// Symbols are written in capitals.
    pub uppercase: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Timeframe {
    /// SpeedyCharts' name: "1d".
    pub tf: String,
    /// The API's name for it, put in place of `{interval}`: "1day".
    pub name: String,
    /// The most days one request may ask for; 0: no limit.
    pub days: i64,
    /// How many days back the API goes; 0: no limit.
    pub history: i64,
}

/// How `{from}` and `{to}` are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dates {
    /// 2026-12-28
    #[default]
    Date,
    /// 2026-12-28 23:59:59
    Datetime,
    Seconds,
    Millis,
}

/// Paths into the answer, names or list positions joined by `/`. The columns are looked
/// up from `rows`: in each of its entries, or as lists of their own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fields {
    pub rows: String,
    /// `*` when `rows` is keyed by time.
    pub time: String,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    /// Empty: the API has none.
    pub volume: String,
    /// Where the answer names the exchange and its clock (from the top), if it does.
    pub exchange: String,
    pub utc_offset: String,
}

impl Api {
    /// Check the description, and return the site its key belongs to.
    pub fn check(&self) -> Result<String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 40
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !id_ok {
            return err("the name needs at least one letter or digit");
        }
        if RESERVED.contains(&self.id.as_str()) {
            return err(format!(
                "\"{}\" is a built-in source; choose another name",
                self.id
            ));
        }
        let Some((_, rest)) = self.url.split_once("://") else {
            return err("the address must start with https://");
        };
        let site = rest.split(['/', '?', '#']).next().unwrap_or("");
        // The site is fixed: neither a symbol nor a key may choose where requests go.
        if site.contains(['{', '}', '@', '\\']) {
            return err("the site's name can't hold a placeholder or a login");
        }
        let url = self.address("X", "x", "k", NaiveDate::default(), NaiveDate::default())?;
        let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if url.scheme() != "https" && !(url.scheme() == "http" && local) {
            return err("the address must start with https:// (http:// only for this computer)");
        }
        if !self.url.contains("{symbol}") {
            return err("the address needs {symbol} where the symbol goes");
        }
        if self.timeframes.is_empty() {
            return err("name at least one timeframe");
        }
        for t in &self.timeframes {
            if tf_secs(&t.tf).is_none() {
                return err(format!(
                    "\"{}\" is not a timeframe; write 1m, 15m, 1h, 1d, 1w or 1M",
                    t.tf
                ));
            }
        }
        Ok(url.origin().ascii_serialization())
    }

    /// Whether requests carry a key.
    pub fn needs_key(&self) -> bool {
        self.url.contains("{key}") || self.headers.iter().any(|h| h.1.contains("{key}"))
    }

    fn timeframe(&self, tf: &str) -> Result<&Timeframe> {
        self.timeframes
            .iter()
            .find(|t| t.tf == tf)
            .ok_or_else(|| Error(format!("{} has no {tf} bars set up", self.name)))
    }

    fn symbol(&self, s: &str) -> Result<String> {
        let s = s.trim();
        if s.is_empty() || s.len() > 100 || s.chars().any(char::is_control) {
            return err("type a symbol");
        }
        Ok(if self.uppercase {
            s.to_uppercase()
        } else {
            s.into()
        })
    }

    fn address(
        &self,
        symbol: &str,
        interval: &str,
        key: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Url> {
        let (first, last) = (day_time(from), day_time(to) + DAY - 1);
        let (from, to) = match self.dates {
            Dates::Date => (from.to_string(), to.to_string()),
            Dates::Datetime => (format!("{from} 00:00:00"), format!("{to} 23:59:59")),
            Dates::Seconds => (first.to_string(), last.to_string()),
            Dates::Millis => ((first * 1000).to_string(), (last * 1000 + 999).to_string()),
        };
        let values = [
            ("symbol", symbol),
            ("interval", interval),
            ("from", &from),
            ("to", &to),
            ("key", key),
        ];
        let text = fill(&self.url, &values, |name, v| match name {
            // Part of the description, not something typed: "1/day" is two path parts.
            "interval" => v.into(),
            _ => percent(v),
        })?;
        // The parser's own message holds no address.
        Url::parse(&text).map_err(|e| Error(format!("the address is not valid: {e}")))
    }
}

/// `template` with each `{name}` replaced in one pass, so a value can't hold another
/// placeholder.
fn fill(
    template: &str,
    values: &[(&str, &str)],
    write: fn(&str, &str) -> String,
) -> Result<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('}') else {
            return err("a { in the address has no }");
        };
        let name = &rest[i + 1..i + j];
        let Some((_, v)) = values.iter().find(|(n, _)| *n == name) else {
            return err(format!(
                "{{{name}}} is not known; use {{symbol}}, {{interval}}, {{from}}, {{to}} and {{key}}"
            ));
        };
        out.push_str(&write(name, v));
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Safe both as one part of a path and in a query.
fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Seconds in a timeframe (a month counts as 28 days).
fn tf_secs(tf: &str) -> Option<i64> {
    let unit = tf.chars().last()?;
    let n: i64 = tf[..tf.len() - unit.len_utf8()].parse().ok()?;
    let secs = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => DAY,
        'w' => 7 * DAY,
        'M' => 28 * DAY,
        _ => return None,
    };
    (1..=1_000).contains(&n).then_some(n * secs)
}

// Keys.

#[derive(Serialize, Deserialize)]
struct SavedKey {
    /// The site the key was given for.
    site: String,
    key: String,
}

fn key_name(id: &str) -> String {
    format!("api.{id}")
}

pub fn save_key(api: &Api, key: &str) -> Result<()> {
    let site = api.check()?;
    let key = clean_key(key)?;
    let saved = serde_json::to_string(&SavedKey { site, key })?;
    secrets::set(&key_name(&api.id), &saved)
}

pub fn forget_key(id: &str) -> Result<()> {
    secrets::delete(&key_name(id))
}

/// Whether a key is kept for this API and the site it now names.
pub fn has_key(api: &Api) -> Result<bool> {
    let site = api.check()?;
    Ok(saved_key(&api.id)?.is_some_and(|k| k.site == site))
}

fn saved_key(id: &str) -> Result<Option<SavedKey>> {
    Ok(secrets::get(&key_name(id))?.and_then(|s| serde_json::from_str(&s).ok()))
}

fn clean_key(key: &str) -> Result<String> {
    let key = key.trim();
    if key.is_empty() || key.len() > 2_000 || key.chars().any(char::is_control) {
        return err("type the API key");
    }
    Ok(key.into())
}

/// The key to send: the one typed, else the saved one, if it was given for this site.
fn key_for(api: &Api, typed: Option<&str>) -> Result<String> {
    let site = api.check()?;
    if !api.needs_key() {
        return Ok(String::new());
    }
    if let Some(k) = typed.filter(|k| !k.trim().is_empty()) {
        return clean_key(k);
    }
    match saved_key(&api.id)? {
        Some(k) if k.site == site => Ok(k.key),
        Some(k) => err(format!(
            "the saved key belongs to {}; type the key for {site}",
            k.site
        )),
        None => err(format!("{} needs an API key", api.name)),
    }
}

// Requests.

struct Session<'a> {
    api: &'a Api,
    key: String,
    http: Client,
    cancelled: &'a dyn Fn() -> bool,
}

/// Why a request brought nothing.
#[derive(Debug)]
enum Miss {
    /// The API answered, and said no.
    Refused(String),
    /// No proper answer, too many requests, or stopped by the user.
    Failed(String),
}

impl Miss {
    fn text(self) -> String {
        match self {
            Miss::Refused(s) | Miss::Failed(s) => s,
        }
    }
}

impl<'a> Session<'a> {
    fn new(api: &'a Api, key: String, cancelled: &'a dyn Fn() -> bool) -> Result<Self> {
        // Own headers travel along on redirects, the key among them: stay on the site.
        let policy = reqwest::redirect::Policy::custom(|a| {
            let same = a
                .previous()
                .last()
                .is_some_and(|p| p.origin() == a.url().origin());
            if same && a.previous().len() < 5 {
                a.follow()
            } else {
                a.stop()
            }
        });
        let http = Client::builder()
            .timeout(StdDuration::from_secs(60))
            .user_agent(USER_AGENT)
            .redirect(policy)
            .build()?;
        Ok(Self {
            api,
            key,
            http,
            cancelled,
        })
    }

    /// `text` without the key.
    fn hide(&self, text: &str) -> String {
        if self.key.is_empty() {
            return text.into();
        }
        text.replace(&self.key, "•••")
            .replace(&percent(&self.key), "•••")
    }

    fn sleep(&self, until: Instant) -> std::result::Result<(), Miss> {
        loop {
            if (self.cancelled)() {
                return Err(Miss::Failed("stopped".into()));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            std::thread::sleep(left.min(StdDuration::from_millis(200)));
        }
    }

    /// Wait for this API's next turn; everything that asks it shares the spacing.
    fn turn(&self) -> std::result::Result<(), Miss> {
        static NEXT: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
        let gap = match self.api.per_minute {
            0 => StdDuration::from_millis(250),
            n => StdDuration::from_secs_f64(60.0 / n as f64),
        };
        let at = {
            let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let at = next.get(&self.api.id).map_or(now, |t| (*t).max(now));
            next.insert(self.api.id.clone(), at + gap);
            at
        };
        self.sleep(at)
    }

    fn get(
        &self,
        symbol: &str,
        tf: &Timeframe,
        from: NaiveDate,
        to: NaiveDate,
        say: &mut dyn FnMut(String),
    ) -> std::result::Result<Vec<u8>, Miss> {
        let failed = |e: Error| Miss::Failed(self.hide(&e.0));
        let url = self
            .api
            .address(symbol, &tf.name, &self.key, from, to)
            .map_err(failed)?;
        let mut attempt = 0;
        loop {
            attempt += 1;
            self.turn()?;
            let mut req = self.http.get(url.clone());
            for (name, value) in &self.api.headers {
                let v = fill(value, &[("key", &self.key)], |_, v| v.into()).map_err(failed)?;
                req = req.header(name.trim(), v);
            }
            let wait = match req.send() {
                Ok(r) if r.status().as_u16() == 429 => {
                    let after = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok());
                    if attempt >= 4 {
                        return Err(Miss::Failed(format!(
                            "{} says there were too many requests; try later, or lower \"requests a minute\"",
                            self.api.name
                        )));
                    }
                    let wait = after.unwrap_or(20 * attempt).clamp(1, 120);
                    say(format!(
                        "{} asks to slow down; waiting {wait} s",
                        self.api.name
                    ));
                    wait
                }
                Ok(r) if r.status().is_server_error() && attempt < 3 => 2 * attempt,
                Ok(r) => return self.body(r),
                Err(_) if attempt < 3 => 2 * attempt,
                // The error's own text would show the address, key included.
                Err(e) => return Err(Miss::Failed(self.hide(&chain(&e.without_url())))),
            };
            self.sleep(Instant::now() + StdDuration::from_secs(wait))?;
        }
    }

    fn body(&self, r: Response) -> std::result::Result<Vec<u8>, Miss> {
        let status = r.status();
        if status.is_redirection() {
            let to = r
                .headers()
                .get("location")
                .and_then(|l| r.url().join(l.to_str().ok()?).ok())
                .and_then(|u| u.host_str().map(str::to_string));
            return Err(Miss::Refused(match to {
                Some(h) => format!("the site sends requests on to {h}; use that address instead"),
                None => "the site sends requests on to another address".into(),
            }));
        }
        let mut body = Vec::new();
        r.take(MAX_BODY + 1)
            .read_to_end(&mut body)
            .map_err(|e| Miss::Failed(self.hide(&e.to_string())))?;
        if body.len() as u64 > MAX_BODY {
            return Err(Miss::Failed("the answer is larger than 64 MB".into()));
        }
        if status.is_success() {
            return Ok(body);
        }
        let why = complaint(&body).unwrap_or_default();
        let text = format!("{status} {why}");
        let text = self.hide(text.trim());
        Err(if status.is_client_error() {
            Miss::Refused(text)
        } else {
            Miss::Failed(text)
        })
    }
}

/// An error with its causes: reqwest's own text only says that sending failed.
fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut next = e.source();
    while let Some(s) = next {
        out = format!("{out}: {s}");
        next = s.source();
    }
    out
}

/// What an API says went wrong, from the usual places in its answer.
fn complaint(body: &[u8]) -> Option<String> {
    const NAMES: &[&str] = &[
        "message",
        "errormessage",
        "error",
        "description",
        "detail",
        "information",
        "note",
        "msg",
    ];
    fn find(v: &Value, depth: usize) -> Option<String> {
        let o = match v {
            Value::Object(o) if depth < 4 => o,
            Value::Array(a) => return find(a.first()?, depth + 1),
            _ => return None,
        };
        for name in NAMES {
            for (k, v) in o {
                if plain(k) == *name
                    && let Some(s) = v.as_str().filter(|s| !s.trim().is_empty())
                {
                    return Some(s.to_string());
                }
            }
        }
        o.values().find_map(|v| find(v, depth + 1))
    }
    let text = match serde_json::from_slice::<Value>(body) {
        Ok(v) => find(&v, 0)?,
        Err(_) => {
            let s = String::from_utf8_lossy(body);
            let s = s.trim();
            if s.is_empty() || s.starts_with('<') {
                return None;
            }
            s.to_string()
        }
    };
    Some(text.chars().take(300).collect())
}

// Reading the answer.

/// JSON as it is; CSV as a list of objects, one per line.
fn read(body: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(body).map_err(|_| Error("the answer is not text".into()))?;
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.starts_with(['{', '[']) {
        return serde_json::from_str(text)
            .map_err(|e| Error(format!("the answer is not valid JSON: {e}")));
    }
    let head = text.lines().next().unwrap_or("");
    if head.is_empty() || head.starts_with('<') {
        return err("the answer is neither JSON nor CSV");
    }
    let delimiter = *b",;\t|"
        .iter()
        .max_by_key(|&&c| (head.bytes().filter(|&b| b == c).count(), c == b','))
        .unwrap_or(&b',');
    let mut r = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let names: Vec<String> = r.headers()?.iter().map(str::to_string).collect();
    let at = |n: &str| names.iter().position(|h| plain(h) == n);
    // A date and a clock in two columns make one time.
    let split = at("date").zip(at("time"));
    let mut rows = Vec::new();
    for rec in r.records() {
        let rec = rec?;
        let mut o: Map<String, Value> = names
            .iter()
            .zip(rec.iter())
            .map(|(n, v)| (n.clone(), v.into()))
            .collect();
        if let Some((d, t)) = split
            && let (Some(d), Some(t)) = (rec.get(d), rec.get(t))
        {
            o.insert("datetime".into(), format!("{d} {t}").into());
        }
        rows.push(Value::Object(o));
    }
    Ok(Value::Array(rows))
}

/// A field name without case, numbering and punctuation: "1. open" is "open".
fn plain(s: &str) -> String {
    let s = s.trim();
    let s = match s.split_once(". ") {
        Some((n, rest)) if n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => s,
    };
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

const TIME: &[&str] = &[
    "datetime",
    "timestamp",
    "time",
    "date",
    "t",
    "opentime",
    "starttime",
    "start",
    "timeperiodstart",
    "day",
    "ts",
];
const OPEN: &[&str] = &["open", "o", "openprice", "priceopen"];
const HIGH: &[&str] = &["high", "h", "highprice", "pricehigh", "max"];
const LOW: &[&str] = &["low", "l", "lowprice", "pricelow", "min"];
const CLOSE: &[&str] = &["close", "c", "closeprice", "priceclose"];
const VOLUME: &[&str] = &["volume", "v", "vol", "volumetraded", "basevolume"];

/// The object's own name for one of `names`, the likelier ones first.
fn named(o: &Map<String, Value>, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|n| o.keys().find(|k| plain(k) == *n).cloned())
}

/// The value at `path` (names or list positions, joined by `/`).
fn at<'v>(v: &'v Value, path: &str) -> Option<&'v Value> {
    let mut v = v;
    let mut rest = path;
    while !rest.is_empty() {
        // A name may hold a slash itself: the longest that fits wins.
        let mut end = rest.len();
        loop {
            let part = &rest[..end];
            let next = match v {
                Value::Object(o) => o.get(part),
                Value::Array(a) => part.parse::<usize>().ok().and_then(|i| a.get(i)),
                _ => None,
            };
            if let Some(n) = next {
                v = n;
                rest = rest[end..].strip_prefix('/').unwrap_or("");
                break;
            }
            end = part.rfind('/')?;
        }
    }
    Some(v)
}

fn join(a: &str, b: &str) -> String {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.into(),
        (_, true) => a.into(),
        _ => format!("{a}/{b}"),
    }
}

fn number(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().replace(',', "").parse().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// A bar's time, UTC seconds; `offset` is for times without a zone.
fn stamp(v: &Value, offset: i64) -> Option<i64> {
    match v {
        Value::Number(n) => Some(epoch_to_secs(
            n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))?,
        )),
        Value::String(s) => parse_time(s, offset),
        _ => None,
    }
    // 1971 to 2200: anything else is not a time.
    .filter(|t| (31_536_000..7_258_118_400).contains(t))
}

/// Find the bars in an answer: the largest thing in it that looks like candles.
pub fn detect(v: &Value) -> Option<Fields> {
    let mut best: Option<(usize, Fields)> = None;
    walk(v, "", 0, &mut |rows, f| {
        if best.as_ref().is_none_or(|b| rows > b.0) {
            best = Some((rows, f));
        }
    });
    best.map(|b| b.1)
}

fn walk(v: &Value, path: &str, depth: usize, found: &mut dyn FnMut(usize, Fields)) {
    if let Some((n, f)) = layout(v, path) {
        found(n, f);
        return;
    }
    if depth >= 6 {
        return;
    }
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                walk(v, &join(path, k), depth + 1, found);
            }
        }
        // The first entries: other instruments would only repeat the layout.
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate().take(3) {
                walk(v, &join(path, &i.to_string()), depth + 1, found);
            }
        }
        _ => {}
    }
}

fn prices(o: &Map<String, Value>) -> Option<Fields> {
    Some(Fields {
        open: named(o, OPEN)?,
        high: named(o, HIGH)?,
        low: named(o, LOW)?,
        close: named(o, CLOSE)?,
        volume: named(o, VOLUME).unwrap_or_default(),
        ..Default::default()
    })
}

/// How many bars `v` holds, and where, if it is a series of candles.
fn layout(v: &Value, path: &str) -> Option<(usize, Fields)> {
    let rows = path.to_string();
    match v {
        Value::Array(a) => match a.first()? {
            Value::Object(o) => {
                let time = TIME.iter().find_map(|n| {
                    o.iter()
                        .find(|(k, v)| plain(k) == *n && stamp(v, 0).is_some())
                        .map(|(k, _)| k.clone())
                })?;
                let f = prices(o)?;
                number(&o[&f.open])?;
                Some((a.len(), Fields { rows, time, ..f }))
            }
            Value::Array(first) => {
                stamp(first.first()?, 0)?;
                // The usual orders; the right one never has a high below a low.
                let order = [[1, 2, 3, 4], [3, 2, 1, 4], [1, 3, 4, 2]]
                    .into_iter()
                    .find(|ix| {
                        a.iter().take(500).all(|r| {
                            let [o, h, l, c] = ix.map(|i| r.get(i).and_then(number));
                            match (o, h, l, c) {
                                (Some(o), Some(h), Some(l), Some(c)) => {
                                    h >= o.max(c) && l <= o.min(c)
                                }
                                _ => false,
                            }
                        })
                    })?;
                let [open, high, low, close] = order.map(|i| i.to_string());
                let volume = if first.get(5).and_then(number).is_some() {
                    "5".into()
                } else {
                    String::new()
                };
                let f = Fields {
                    rows,
                    time: "0".into(),
                    open,
                    high,
                    low,
                    close,
                    volume,
                    ..Default::default()
                };
                Some((a.len(), f))
            }
            _ => None,
        },
        Value::Object(o) => {
            // Keyed by date.
            if let Some((k, Value::Object(row))) = o.iter().next()
                && parse_time(k, 0).is_some()
                && let Some(f) = prices(row)
            {
                let time = "*".into();
                return Some((o.len(), Fields { rows, time, ..f }));
            }
            // A list per column; the prices may sit deeper than the times.
            let (time, n) = TIME.iter().find_map(|n| {
                o.iter().find_map(|(k, v)| {
                    let a = v.as_array()?;
                    (plain(k) == *n && stamp(a.first()?, 0).is_some()).then(|| (k.clone(), a.len()))
                })
            })?;
            let (at, f) = columns(v, "", n, 0)?;
            let f = Fields {
                rows,
                time,
                open: join(&at, &f.open),
                high: join(&at, &f.high),
                low: join(&at, &f.low),
                close: join(&at, &f.close),
                volume: if f.volume.is_empty() {
                    f.volume
                } else {
                    join(&at, &f.volume)
                },
                ..Default::default()
            };
            Some((n, f))
        }
        _ => None,
    }
}

/// The object below `v` whose price columns are lists of `n`.
fn columns(v: &Value, path: &str, n: usize, depth: usize) -> Option<(String, Fields)> {
    let child = |k: &str, v: &Value| columns(v, &join(path, k), n, depth + 1);
    match v {
        Value::Object(o) => {
            if let Some(f) = prices(o)
                && [&f.open, &f.high, &f.low, &f.close]
                    .iter()
                    .all(|k| o[*k].as_array().is_some_and(|a| a.len() == n))
            {
                return Some((path.into(), f));
            }
            if depth >= 4 {
                return None;
            }
            o.iter().find_map(|(k, v)| child(k, v))
        }
        Value::Array(a) if depth < 4 => child("0", a.first()?),
        _ => None,
    }
}

/// The bars of an answer, with the exchange and its clock.
struct Parsed {
    bars: Bars,
    fields: Fields,
    meta: SeriesMeta,
}

fn parse(api: &Api, v: &Value, tf: &str) -> Result<Parsed> {
    let f = match &api.fields {
        Some(f) => f.clone(),
        None => detect(v).ok_or_else(|| Error("no candles found in the answer".into()))?,
    };
    let secs = tf_secs(tf).ok_or_else(|| Error(format!("{tf} is not a timeframe")))?;
    let said = |path: &str| (!path.is_empty()).then(|| at(v, path)).flatten();
    let meta = SeriesMeta {
        exchange: said(&f.exchange)
            .and_then(|x| x.as_str())
            .unwrap_or(&api.exchange)
            .to_string(),
        utc_offset_secs: said(&f.utc_offset)
            .and_then(Value::as_i64)
            .filter(|o| o.abs() <= DAY)
            .unwrap_or(api.utc_offset_secs),
    };
    let offset = meta.utc_offset_secs;
    let top =
        at(v, &f.rows).ok_or_else(|| Error(format!("the answer has nothing at \"{}\"", f.rows)))?;
    let mut bars = Bars::default();
    let mut upside_down = 0;
    let mut push = |time: Option<i64>, x: [Option<f64>; 5]| {
        // A bar without a trade has no prices.
        let (Some(t), [Some(o), Some(h), Some(l), Some(c), v]) = (time, x) else {
            return;
        };
        upside_down += usize::from(h < l);
        let t = if secs >= DAY {
            trading_day(t, offset)
        } else {
            t
        };
        bars.push(t, o, h, l, c, v.unwrap_or(0.0));
    };
    let paths = [&f.open, &f.high, &f.low, &f.close, &f.volume];
    let cell = |row: &Value, p: &String| {
        (!p.is_empty())
            .then(|| at(row, p).and_then(number))
            .flatten()
    };
    match top {
        Value::Array(rows) => {
            for r in rows {
                push(
                    at(r, &f.time).and_then(|t| stamp(t, offset)),
                    paths.map(|p| cell(r, p)),
                );
            }
        }
        Value::Object(o) if f.time == "*" => {
            for (k, r) in o {
                push(parse_time(k, offset), paths.map(|p| cell(r, p)));
            }
        }
        Value::Object(_) => {
            let list = |p: &String| {
                (!p.is_empty())
                    .then(|| at(top, p).and_then(Value::as_array))
                    .flatten()
            };
            let times =
                list(&f.time).ok_or_else(|| Error(format!("no times at \"{}\"", f.time)))?;
            let cols = paths.map(list);
            for (i, t) in times.iter().enumerate() {
                push(
                    stamp(t, offset),
                    cols.map(|c| c.and_then(|c| c.get(i)).and_then(number)),
                );
            }
        }
        _ => return err(format!("\"{}\" holds no bars", f.rows)),
    }
    if upside_down * 100 > bars.len() {
        return err("highs are below lows: the columns are mixed up");
    }
    let mut bars = sorted_unique(bars);
    if secs < DAY {
        drop_quote(&mut bars, secs);
    } else if secs > DAY {
        bars = by_period(&bars, tf);
    }
    Ok(Parsed {
        bars,
        fields: f,
        meta,
    })
}

/// 00:00 UTC of a daily (or longer) bar's date. Some APIs stamp it so already, others
/// with the exchange's midnight or opening.
fn trading_day(t: i64, offset: i64) -> i64 {
    if t % DAY == 0 {
        return t;
    }
    // An hour's room: the exchange's midnight moves with summer time, `offset` doesn't.
    (t + offset + 3600).div_euclid(DAY) * DAY
}

/// Weeks stamped on their Monday and months on their first day, as the app's own are.
/// Yahoo adds the newest day to the week or month it is in: the first of a period counts.
fn by_period(b: &Bars, tf: &str) -> Bars {
    let start = |t: i64| {
        let d = DateTime::<Utc>::from_timestamp(t, 0)?.date_naive();
        Some(day_time(match tf {
            "1w" => d - Duration::days(d.weekday().num_days_from_monday().into()),
            "1M" => d.with_day(1)?,
            _ => d,
        }))
    };
    let mut out = Bars::default();
    for i in 0..b.len() {
        let t = start(b.time[i]).unwrap_or(b.time[i]);
        if out.time.last() != Some(&t) {
            out.push(t, b.open[i], b.high[i], b.low[i], b.close[i], b.volume[i]);
        }
    }
    out
}

/// Some APIs (Yahoo) end an intraday series with the last price, stamped when it was
/// made. That is not a bar.
fn drop_quote(b: &mut Bars, secs: i64) {
    let n = b.len();
    if secs < 60 || n < 2 {
        return;
    }
    let i = n - 1;
    let flat = b.high[i] == b.low[i] && b.volume[i] == 0.0 && b.volume[i - 1] > 0.0;
    if flat || b.time[i] % 60 != 0 || b.time[i] - b.time[i - 1] < secs {
        b.time.pop();
        for c in [
            &mut b.open,
            &mut b.high,
            &mut b.low,
            &mut b.close,
            &mut b.volume,
        ] {
            c.pop();
        }
    }
}

// What the app asks for.

/// What a trial request brought, for the user to check.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub bars: usize,
    /// The newest bars: time, open, high, low, close, volume.
    pub sample: Vec<[f64; 6]>,
    pub fields: Option<Fields>,
    pub exchange: String,
    /// What went wrong, if anything.
    pub problem: Option<String>,
    /// The start of the answer, without the key.
    pub answer: String,
}

/// Ask the API once, and say what was understood. Stores nothing.
pub fn try_out(
    api: &Api,
    typed_key: Option<&str>,
    symbol: &str,
    timeframe: &str,
    today: NaiveDate,
) -> Result<Trial> {
    let key = key_for(api, typed_key)?;
    let symbol = api.symbol(symbol)?;
    let tf = api.timeframe(timeframe)?;
    let never = || false;
    let s = Session::new(api, key, &never)?;
    let bars = 30 * tf_secs(timeframe).unwrap_or(DAY) / DAY;
    let days = bars.clamp(7, 3_650);
    let days = if tf.days > 0 { days.min(tf.days) } else { days };
    let from = today - Duration::days(days - 1);
    let body = match s.get(&symbol, tf, from, today, &mut |_| {}) {
        Ok(b) => b,
        Err(m) => {
            return Ok(Trial {
                problem: Some(m.text()),
                ..Default::default()
            });
        }
    };
    let head = String::from_utf8_lossy(&body[..body.len().min(20_000)]).into_owned();
    let mut t = Trial {
        answer: s.hide(&head).chars().take(2_000).collect(),
        ..Default::default()
    };
    match read(&body).and_then(|v| parse(api, &v, timeframe)) {
        Ok(p) => {
            let b = &p.bars;
            t.bars = b.len();
            t.sample = (b.len().saturating_sub(5)..b.len())
                .map(|i| {
                    let t = b.time[i] as f64;
                    [t, b.open[i], b.high[i], b.low[i], b.close[i], b.volume[i]]
                })
                .collect();
            t.exchange = p.meta.exchange;
            t.fields = Some(p.fields);
            if t.bars == 0 {
                t.problem = Some("the answer holds no bars; check the symbol".into());
            }
        }
        Err(e) => {
            let why = complaint(&body).map(|c| s.hide(&c)).unwrap_or(e.0);
            t.problem = Some(why);
        }
    }
    Ok(t)
}

#[derive(Debug, Serialize)]
pub struct Fetched {
    pub fetched: usize,
    pub total: usize,
    /// The name the series is stored under.
    pub symbol: String,
    /// Why older bars are missing, if they are.
    pub note: Option<String>,
}

/// The dates to ask for, newest first, each at most `days` long.
fn windows(from: NaiveDate, to: NaiveDate, days: i64) -> Vec<(NaiveDate, NaiveDate)> {
    if days <= 0 {
        return vec![(from, to)];
    }
    let mut out = Vec::new();
    let mut end = to;
    while end >= from && out.len() <= MAX_REQUESTS {
        let start = (end - Duration::days(days - 1)).max(from);
        out.push((start, end));
        end = start - Duration::days(1);
    }
    out
}

/// What to fetch.
pub enum Span {
    /// Everything since a date.
    From(NaiveDate),
    /// From the newest stored bar on.
    Update,
}

/// Fetch a symbol's bars and merge them into the store as `<id>/<symbol>/<timeframe>`.
///
/// Newest first, so a history longer than the API's ends in a note, not an error. An
/// update is all or nothing: half of one would leave a hole in the series.
#[allow(clippy::too_many_arguments)]
pub fn fetch_into(
    store: &dyn BarStore,
    api: &Api,
    symbol: &str,
    timeframe: &str,
    span: Span,
    today: NaiveDate,
    cancelled: &dyn Fn() -> bool,
    say: &mut dyn FnMut(String),
) -> Result<Fetched> {
    let key = key_for(api, None)?;
    let symbol = api.symbol(symbol)?;
    let tf = api.timeframe(timeframe)?;
    let series = SeriesKey::new(&api.id, &symbol, timeframe);
    let secs = tf_secs(timeframe).unwrap_or(DAY);
    // The newest stored bar: an update replaces it, for it may be half a bar.
    let last = match span {
        Span::From(_) => None,
        Span::Update => Some(
            store
                .read(&series, None, None)?
                .time
                .last()
                .copied()
                .ok_or_else(|| Error(format!("no stored {timeframe} bars of {symbol}")))?,
        ),
    };
    let update = last.is_some();
    let mut from = match (span, last) {
        (Span::From(d), _) => d,
        // Some days more: the exchange's date may not be UTC's, and a week or month asked
        // for from its middle may come cut short.
        (_, last) => {
            DateTime::<Utc>::from_timestamp(last.unwrap_or(0), 0)
                .unwrap_or_default()
                .date_naive()
                - Duration::days(if secs > DAY { 35 } else { 1 })
        }
    };
    if from > today {
        return err("the first date is in the future");
    }
    let mut note = None;
    let oldest = today - Duration::days((tf.history - 1).max(0));
    if tf.history > 0 && from < oldest {
        if update {
            return err(format!(
                "{symbol} was last updated too long ago: {} keeps {timeframe} bars for {} days. Fetch it again from {oldest}",
                api.name, tf.history
            ));
        }
        from = oldest;
        note = Some(format!(
            "{} keeps {timeframe} bars for {} days",
            api.name, tf.history
        ));
    }
    // Without dates in the address, every request brings the same.
    let dated = api.url.contains("{from}") || api.url.contains("{to}");
    let spans = windows(from, today, if dated { tf.days } else { 0 });
    if spans.len() > MAX_REQUESTS {
        return err(format!(
            "that needs more than {MAX_REQUESTS} requests; start at a later date"
        ));
    }
    let s = Session::new(api, key, cancelled)?;
    let mut batch = Batch::default();
    let mut meta = SeriesMeta::default();
    let mut empty = 0;
    for (i, (a, b)) in spans.iter().enumerate() {
        say(match spans.len() {
            1 => format!("{symbol}: asking {}", api.name),
            n => format!("{symbol}: {a} to {b} (request {} of up to {n})", i + 1),
        });
        let have = batch.series.get(&symbol).is_some_and(|b| !b.is_empty());
        let got = match s.get(&symbol, tf, *a, *b, say) {
            Ok(body) => read(&body).and_then(|v| parse(api, &v, timeframe)).map_err(
                // "No candles" alone would hide what the API says about it.
                |e| Miss::Refused(complaint(&body).map_or(e.0, |c| s.hide(&c))),
            ),
            Err(m) => Err(m),
        };
        match got {
            Ok(p) => {
                if p.bars.is_empty() {
                    // One can be a holiday; two in a row are before the first trade.
                    empty += 1;
                    if empty >= 2 && !update {
                        break;
                    }
                    continue;
                }
                empty = 0;
                if meta == SeriesMeta::default() {
                    meta = p.meta;
                }
                // Yahoo adds today's last price to old dates too.
                let end = if dated {
                    day_time(*b) + 2 * DAY
                } else {
                    i64::MAX
                };
                let first = last.unwrap_or(day_time(from));
                let b = &p.bars;
                for i in (0..b.len()).filter(|&i| (first..end).contains(&b.time[i])) {
                    batch.push(
                        &symbol,
                        b.time[i],
                        [b.open[i], b.high[i], b.low[i], b.close[i], b.volume[i]],
                    );
                }
            }
            Err(m) if !have || update => return err(m.text()),
            Err(m) => {
                note = Some(format!(
                    "nothing before {}: {}",
                    *b + Duration::days(1),
                    m.text()
                ));
                break;
            }
        }
    }
    let (_, fetched) = batch.write(store, &api.id, timeframe, &meta)?;
    if fetched == 0 {
        return err(format!(
            "{} has no bars of {symbol} for these dates",
            api.name
        ));
    }
    Ok(Fetched {
        fetched,
        total: store.read(&series, None, None)?.len(),
        symbol,
        note,
    })
}

#[cfg(test)]
mod tests;
