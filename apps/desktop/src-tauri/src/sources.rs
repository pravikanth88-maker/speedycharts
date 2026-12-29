//! Data-source commands: Zerodha Kite (keys, daily login, search, history) and the NSE
//! and MCX bhavcopy importers. Long jobs run off the UI thread and report progress as
//! `data-progress` events; live Kite quotes arrive as `kite-live` events. Trades and
//! order books can be recorded for the order-flow charts. Keys and tokens stay in the OS
//! keychain: none of these commands returns or logs them.

use chrono::NaiveDate;
use serde::Serialize;
use speedycharts_adapters::{custom, kite, mcx, nse, record, ticker};
use speedycharts_store::flow::{FlowStore, flow_root};
use speedycharts_store::{BarStore, default_root};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, State};

/// Today's Kite instrument list (fetched once a day), the login's cancel switch, and the
/// live connection.
#[derive(Default)]
pub struct Sources {
    live: Mutex<Option<Live>>,
    /// One catch-up at a time: they share Kite's rate limit and may touch one series.
    catch_up: Mutex<()>,
    instruments: Mutex<Option<(NaiveDate, Vec<kite::Instrument>)>>,
    cancel_login: AtomicBool,
    cancel_api: AtomicBool,
    kite_record: Arc<Mutex<KiteRecord>>,
    binance_record: Mutex<BTreeMap<String, record::BinanceRecorder>>,
}

/// The live instruments to record ("NSE:RELIANCE"), and their recordings under way.
#[derive(Default)]
struct KiteRecord {
    keys: BTreeSet<String>,
    recorder: Option<record::KiteRecorder>,
}

impl KiteRecord {
    /// Take in what the ticker says. Fails when the recordings can't be written.
    fn event(&mut self, names: &Names, e: &ticker::Event) -> Result<(), String> {
        match e {
            ticker::Event::Connected => Ok(()),
            ticker::Event::Disconnected { .. } | ticker::Event::Stopped(_) => self.stop(|_| false),
            ticker::Event::Quotes(q) => {
                let names = names.lock().map_err(|e| e.to_string())?;
                for q in q {
                    let Some(key) = names.get(&q.token).filter(|k| self.keys.contains(*k)) else {
                        continue;
                    };
                    self.recorder
                        .get_or_insert_with(|| record::KiteRecorder::new(recordings()))
                        .quote(key, q)
                        .map_err(|e| e.0)?;
                }
                Ok(())
            }
        }
    }

    fn stop(&mut self, keep: impl Fn(&str) -> bool) -> Result<(), String> {
        match &mut self.recorder {
            Some(r) => r.stop(keep).map_err(|e| e.0),
            None => Ok(()),
        }
    }
}

impl Sources {
    /// End every recording, joining its files. For when the app closes.
    pub fn finish(&self) {
        if let Ok(mut l) = self.live.lock() {
            *l = None;
        }
        if let Ok(mut k) = self.kite_record.lock() {
            let _ = k.stop(|_| false);
        }
        if let Ok(mut b) = self.binance_record.lock() {
            b.clear();
        }
    }
}

fn recordings() -> std::path::PathBuf {
    flow_root(&default_root())
}

#[derive(Clone, Serialize)]
struct Progress {
    task: &'static str,
    text: String,
}

fn progress(app: &AppHandle, task: &'static str, text: String) {
    let _ = app.emit("data-progress", Progress { task, text });
}

pub(crate) fn store() -> Result<Box<dyn BarStore + Send + Sync>, String> {
    speedycharts_store_clickhouse::open().map_err(|e| e.to_string())
}

fn ist_today() -> NaiveDate {
    (chrono::Utc::now() + chrono::Duration::seconds(speedycharts_adapters::IST)).date_naive()
}

fn date(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("bad date {s}"))
}

/// Run blocking work off the UI thread.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn kite_status() -> Result<kite::Status, String> {
    blocking(|| kite::status().map_err(|e| e.0)).await
}

/// Keep the user's API key and secret in the keychain.
#[tauri::command]
pub async fn kite_save_keys(api_key: String, api_secret: String) -> Result<(), String> {
    blocking(move || kite::save_keys(&api_key, &api_secret).map_err(|e| e.0)).await
}

/// Open Kite's login page and wait (up to 15 minutes) for its redirect.
#[tauri::command]
pub async fn kite_login(app: AppHandle, redirect: Option<String>) -> Result<String, String> {
    let url = redirect
        .filter(|r| !r.trim().is_empty())
        .unwrap_or_else(|| kite::DEFAULT_REDIRECT.into());
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        sources.cancel_login.store(false, Ordering::Relaxed);
        kite::login(&url, &|| sources.cancel_login.load(Ordering::Relaxed))
            .map(|s| s.user_id)
            .map_err(|e| e.0)
    })
    .await
}

#[tauri::command]
pub fn kite_login_cancel(sources: State<'_, Sources>) {
    sources.cancel_login.store(true, Ordering::Relaxed);
}

#[tauri::command]
pub async fn kite_logout(sources: State<'_, Sources>, forget_keys: bool) -> Result<(), String> {
    *sources.live.lock().map_err(|e| e.to_string())? = None;
    *sources.instruments.lock().map_err(|e| e.to_string())? = None;
    blocking(move || kite::logout(forget_keys).map_err(|e| e.0)).await
}

/// Today's instrument list, fetched on first use each day.
fn instruments(sources: &Sources) -> Result<Vec<kite::Instrument>, String> {
    let today = ist_today();
    let mut cache = sources.instruments.lock().map_err(|e| e.to_string())?;
    if let Some((d, list)) = cache.as_ref()
        && *d == today
    {
        return Ok(list.clone());
    }
    let mut c = kite::Client::from_keychain().map_err(|e| e.0)?;
    let list = c.instruments().map_err(|e| e.0)?;
    *cache = Some((today, list.clone()));
    Ok(list)
}

#[tauri::command]
pub async fn kite_search(app: AppHandle, query: String) -> Result<Vec<kite::Instrument>, String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        let list = instruments(&sources)?;
        Ok(kite::search(&list, &query, 30)
            .into_iter()
            .cloned()
            .collect())
    })
    .await
}

/// Expiries with options on an underlying, nearest first.
#[tauri::command]
pub async fn kite_expiries(app: AppHandle, symbol: String) -> Result<Vec<NaiveDate>, String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        let list = instruments(&sources)?;
        Ok(kite::expiries(&list, &symbol, ist_today()))
    })
    .await
}

/// The live option chain of one expiry.
#[tauri::command]
pub async fn kite_option_chain(
    app: AppHandle,
    exchange: String,
    symbol: String,
    expiry: String,
) -> Result<kite::OptionChain, String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        let list = instruments(&sources)?;
        let mut client = kite::Client::from_keychain().map_err(|e| e.0)?;
        kite::option_chain(&mut client, &list, &exchange, &symbol, date(&expiry)?).map_err(|e| e.0)
    })
    .await
}

#[derive(Serialize)]
pub struct Fetched {
    fetched: usize,
    total: usize,
    timeframe: String,
}

/// Fetch an instrument's candles into the store (source `kite`).
#[tauri::command]
pub async fn kite_fetch(
    app: AppHandle,
    exchange: String,
    symbol: String,
    timeframe: String,
    from: String,
    to: Option<String>,
) -> Result<Fetched, String> {
    blocking(move || {
        let (from, to) = (
            date(&from)?,
            to.as_deref()
                .map(date)
                .transpose()?
                .unwrap_or_else(ist_today),
        );
        let sources = tauri::Manager::state::<Sources>(&app);
        let list = instruments(&sources)?;
        let inst = list
            .iter()
            .find(|i| i.exchange == exchange && i.symbol == symbol)
            .ok_or(format!("Kite has no {exchange}:{symbol} today"))?;
        let tf = kite::interval(&timeframe)
            .ok_or(format!("Kite has no {timeframe} candles"))?
            .1;
        let mut client = kite::Client::from_keychain().map_err(|e| e.0)?;
        let (fetched, total) =
            kite::fetch_into(&*store()?, &mut client, inst, tf, from, to, &mut |a, b| {
                progress(&app, "kite", format!("{symbol}: {a} to {b}"))
            })
            .map_err(|e| e.0)?;
        Ok(Fetched {
            fetched,
            total,
            timeframe: tf.into(),
        })
    })
    .await
}

/// The names the page knows instruments by ("NSE:RELIANCE"), by Kite token.
type Names = Arc<Mutex<BTreeMap<u32, String>>>;

struct Live {
    ticker: ticker::Ticker,
    names: Names,
}

#[derive(Clone, Serialize)]
struct NamedQuote {
    key: String,
    #[serde(flatten)]
    quote: ticker::Quote,
}

/// The `kite-live` event.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum LiveEvent {
    Quotes { quotes: Vec<NamedQuote> },
    Status { connected: bool, text: String },
}

fn live_event(names: &Names, e: ticker::Event) -> Option<LiveEvent> {
    let status = |connected, text| LiveEvent::Status { connected, text };
    Some(match e {
        ticker::Event::Connected => status(true, String::new()),
        ticker::Event::Disconnected { why, retry_secs } => status(
            false,
            format!("Kite: {why}; trying again in {retry_secs} s"),
        ),
        ticker::Event::Stopped(why) => status(false, why),
        ticker::Event::Quotes(q) => {
            let names = names.lock().ok()?;
            LiveEvent::Quotes {
                quotes: q
                    .into_iter()
                    .filter_map(|quote| {
                        let key = names.get(&quote.token)?.clone();
                        Some(NamedQuote { key, quote })
                    })
                    .collect(),
            }
        }
    })
}

/// Stream live quotes for exactly these instruments ("NSE:RELIANCE"); an empty list
/// closes the connection. Returns the ones Kite doesn't list today.
#[tauri::command]
pub async fn kite_live_set(app: AppHandle, keys: Vec<String>) -> Result<Vec<String>, String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        if keys.is_empty() {
            *sources.live.lock().map_err(|e| e.to_string())? = None;
            let mut rec = sources.kite_record.lock().map_err(|e| e.to_string())?;
            rec.stop(|_| false)?;
            return Ok(Vec::new());
        }
        let list = instruments(&sources)?;
        let mut wanted: BTreeSet<String> = keys.into_iter().collect();
        let mut names = BTreeMap::new();
        for i in &list {
            if let Some(key) = wanted.take(&format!("{}:{}", i.exchange, i.symbol)) {
                names.insert(i.token, key);
            }
        }
        let tokens: BTreeSet<u32> = names.keys().copied().collect();
        {
            // What is no longer streamed ends its recording here, so the gap shows.
            let mut rec = sources.kite_record.lock().map_err(|e| e.to_string())?;
            rec.stop(|k| names.values().any(|n| n == k))?;
        }
        let mut live = sources.live.lock().map_err(|e| e.to_string())?;
        match live.as_ref().filter(|l| l.ticker.running()) {
            _ if tokens.is_empty() => *live = None,
            Some(l) => {
                *l.names.lock().map_err(|e| e.to_string())? = names;
                l.ticker.set(tokens);
            }
            None => {
                let names: Names = Arc::new(Mutex::new(names));
                let (app, shared) = (app.clone(), names.clone());
                let rec = sources.kite_record.clone();
                let ticker = ticker::Ticker::start(tokens, move |e| {
                    if let Ok(mut rec) = rec.lock()
                        && let Err(why) = rec.event(&shared, &e)
                    {
                        // Once: a full disk would fail on every quote.
                        *rec = KiteRecord::default();
                        let _ = app.emit("flow-error", format!("Recording stopped: {why}"));
                    }
                    if let Some(e) = live_event(&shared, e) {
                        let _ = app.emit("kite-live", e);
                    }
                });
                *live = Some(Live { ticker, names });
            }
        }
        Ok(wanted.into_iter().collect())
    })
    .await
}

/// What is being recorded: Kite instruments ("NSE:RELIANCE", while they stream) and
/// Binance symbols.
#[derive(Serialize)]
pub struct Recording {
    kite: Vec<String>,
    binance: Vec<String>,
}

#[tauri::command]
pub fn flow_recording(sources: State<'_, Sources>) -> Result<Recording, String> {
    let kite = sources.kite_record.lock().map_err(|e| e.to_string())?;
    let binance = sources.binance_record.lock().map_err(|e| e.to_string())?;
    Ok(Recording {
        kite: kite.keys.iter().cloned().collect(),
        binance: binance.keys().cloned().collect(),
    })
}

/// Start or stop recording one instrument.
#[tauri::command]
pub async fn flow_record(
    app: AppHandle,
    source: String,
    key: String,
    on: bool,
) -> Result<(), String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        match source.as_str() {
            record::KITE => {
                let mut rec = sources.kite_record.lock().map_err(|e| e.to_string())?;
                if on {
                    rec.keys.insert(key);
                    Ok(())
                } else {
                    rec.keys.remove(&key);
                    rec.stop(|k| k != key)
                }
            }
            record::BINANCE => {
                let mut b = sources.binance_record.lock().map_err(|e| e.to_string())?;
                if !on {
                    b.remove(&key);
                } else if let std::collections::btree_map::Entry::Vacant(slot) =
                    b.entry(key.clone())
                {
                    let tell = app.clone();
                    let r = record::BinanceRecorder::start(recordings(), &key, move |why| {
                        let _ = tell.emit("flow-error", why);
                    });
                    slot.insert(r.map_err(|e| e.0)?);
                }
                Ok(())
            }
            _ => Err(format!("cannot record {source}")),
        }
    })
    .await
}

#[derive(Serialize)]
pub struct FlowEntry {
    source: String,
    instrument: String,
    from: i64,
    to: i64,
}

/// Every recorded instrument, with the span of its recordings (UTC ms).
#[tauri::command]
pub async fn flow_list() -> Result<Vec<FlowEntry>, String> {
    blocking(|| {
        let list = FlowStore::new(recordings()).list().map_err(|e| e.0)?;
        Ok(list
            .into_iter()
            .map(|r| FlowEntry {
                source: r.source,
                instrument: r.instrument,
                from: r.from_ms,
                to: r.to_ms,
            })
            .collect())
    })
    .await
}

/// What was recorded from `from` to `to` (UTC ms), as little-endian f64 values: the
/// numbers of trades, book rows and gaps, and 1 if the sides are estimates; then the
/// trades (time, price, size, 1 for a buy) and the book rows (time, 1 for a bid, price,
/// size) column by column; then each gap's start and end.
#[tauri::command]
pub async fn flow_load(
    app: AppHandle,
    source: String,
    instrument: String,
    from: i64,
    to: i64,
) -> Result<Response, String> {
    blocking(move || {
        if source == record::KITE {
            let sources = tauri::Manager::state::<Sources>(&app);
            let mut rec = sources.kite_record.lock().map_err(|e| e.to_string())?;
            if let Some(r) = &mut rec.recorder {
                r.flush(&instrument).map_err(|e| e.0)?;
            }
        }
        let r = FlowStore::new(recordings())
            .read(&source, &instrument, from, to)
            .map_err(|e| e.0)?;
        Ok(Response::new(encode_flow(&r)))
    })
    .await
}

fn encode_flow(r: &speedycharts_store::flow::Recorded) -> Vec<u8> {
    let flag = |b: bool| f64::from(u8::from(b));
    let rows: Vec<[f64; 4]> = r
        .books
        .iter()
        .flat_map(|d| {
            let t = d.time_ms as f64;
            let bids = d.bids.iter().map(move |&(p, q)| [t, 1.0, p, q]);
            bids.chain(d.asks.iter().map(move |&(p, q)| [t, 0.0, p, q]))
        })
        .collect();
    let mut v = vec![
        r.trades.len() as f64,
        rows.len() as f64,
        r.gaps.len() as f64,
        flag(r.estimated),
    ];
    v.extend(r.trades.iter().map(|t| t.time_ms as f64));
    v.extend(r.trades.iter().map(|t| t.price));
    v.extend(r.trades.iter().map(|t| t.size));
    v.extend(r.trades.iter().map(|t| flag(t.buy)));
    for c in 0..4 {
        v.extend(rows.iter().map(|r| r[c]));
    }
    v.extend(r.gaps.iter().flat_map(|g| [g.0 as f64, g.1 as f64]));
    v.into_iter().flat_map(f64::to_le_bytes).collect()
}

/// Bring a stored Kite series up to now with Kite's own candles. Returns the bars
/// fetched (from the day of the newest stored bar), as [`crate::encode_bars`] lays them out.
#[tauri::command]
pub async fn kite_catch_up(
    app: AppHandle,
    exchange: String,
    symbol: String,
    timeframe: String,
) -> Result<Response, String> {
    blocking(move || {
        let sources = tauri::Manager::state::<Sources>(&app);
        let _one = sources.catch_up.lock().map_err(|e| e.to_string())?;
        let list = instruments(&sources)?;
        let inst = list
            .iter()
            .find(|i| i.exchange == exchange && i.symbol == symbol)
            .ok_or(format!("Kite has no {exchange}:{symbol} today"))?;
        let mut client = kite::Client::from_keychain().map_err(|e| e.0)?;
        let bars = kite::catch_up(&*store()?, &mut client, inst, &timeframe, ist_today())
            .map_err(|e| e.0)?;
        Ok(Response::new(crate::encode_bars(&bars)))
    })
    .await
}

/// Whether the keychain has a key for this API and its site.
#[tauri::command]
pub async fn api_has_key(api: custom::Api) -> Result<bool, String> {
    blocking(move || custom::has_key(&api).map_err(|e| e.0)).await
}

#[tauri::command]
pub async fn api_save_key(api: custom::Api, key: String) -> Result<(), String> {
    blocking(move || custom::save_key(&api, &key).map_err(|e| e.0)).await
}

#[tauri::command]
pub async fn api_forget_key(id: String) -> Result<(), String> {
    blocking(move || custom::forget_key(&id).map_err(|e| e.0)).await
}

/// Ask an API once and say what was understood; `key` is one not saved yet.
#[tauri::command]
pub async fn api_try(
    api: custom::Api,
    key: Option<String>,
    symbol: String,
    timeframe: String,
) -> Result<custom::Trial, String> {
    blocking(move || {
        let today = chrono::Utc::now().date_naive();
        custom::try_out(&api, key.as_deref(), &symbol, &timeframe, today).map_err(|e| e.0)
    })
    .await
}

/// Fetch a symbol from an API into the store: since `from`, or without it, what is new
/// since the last time.
#[tauri::command]
pub async fn api_fetch(
    app: AppHandle,
    api: custom::Api,
    symbol: String,
    timeframe: String,
    from: Option<String>,
) -> Result<custom::Fetched, String> {
    blocking(move || {
        let span = match from {
            Some(d) => custom::Span::From(date(&d)?),
            None => custom::Span::Update,
        };
        let sources = tauri::Manager::state::<Sources>(&app);
        sources.cancel_api.store(false, Ordering::Relaxed);
        custom::fetch_into(
            &*store()?,
            &api,
            &symbol,
            &timeframe,
            span,
            chrono::Utc::now().date_naive(),
            &|| sources.cancel_api.load(Ordering::Relaxed),
            &mut |text| progress(&app, "api", text),
        )
        .map_err(|e| e.0)
    })
    .await
}

#[tauri::command]
pub fn api_cancel(sources: State<'_, Sources>) {
    sources.cancel_api.store(true, Ordering::Relaxed);
}

/// Download NSE bhavcopies for a date range into the store.
#[tauri::command]
pub async fn nse_download(
    app: AppHandle,
    segment: String,
    from: String,
    to: Option<String>,
) -> Result<nse::Summary, String> {
    blocking(move || {
        let seg = nse::Segment::parse(&segment).ok_or(format!("unknown segment {segment}"))?;
        let (from, to) = (
            date(&from)?,
            to.as_deref()
                .map(date)
                .transpose()?
                .unwrap_or_else(ist_today),
        );
        nse::import_range(&*store()?, seg, from, to, |d, i, n| {
            progress(&app, "nse", format!("{d} ({} of {n} days)", i + 1))
        })
        .map_err(|e| e.0)
    })
    .await
}

#[derive(Serialize)]
pub struct Imported {
    files: usize,
    series: usize,
    bars: usize,
}

/// Import bhavcopy files the user picked (`kind`: "nse" or "mcx").
#[tauri::command]
pub async fn bhav_import(kind: String, files: Vec<Vec<u8>>) -> Result<Imported, String> {
    blocking(move || match kind.as_str() {
        "nse" => nse::import_files(&*store()?, &files)
            .map(|s| Imported {
                files: s.files,
                series: s.series,
                bars: s.bars,
            })
            .map_err(|e| e.0),
        "mcx" => mcx::import_files(&*store()?, &files)
            .map(|(files, series, bars)| Imported {
                files,
                series,
                bars,
            })
            .map_err(|e| e.0),
        _ => Err(format!("unknown bhavcopy kind {kind}")),
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_events_name_instruments_and_drop_unknown_tokens() {
        let names: Names = Arc::new(Mutex::new([(1, "NSE:RELIANCE".to_string())].into()));
        let quote = |token| ticker::Quote {
            token,
            last: 10.5,
            ..Default::default()
        };
        let e = live_event(&names, ticker::Event::Quotes(vec![quote(1), quote(2)])).unwrap();
        let v = serde_json::to_value(e).unwrap();
        assert_eq!(v["type"], "quotes");
        assert_eq!(v["quotes"].as_array().unwrap().len(), 1);
        assert_eq!(v["quotes"][0]["key"], "NSE:RELIANCE");
        assert_eq!(v["quotes"][0]["last"], 10.5);
        assert_eq!(v["quotes"][0]["prevClose"], 0.0);
        let v = serde_json::to_value(live_event(&names, ticker::Event::Connected)).unwrap();
        assert_eq!(
            (&v["type"], &v["connected"]),
            (&"status".into(), &true.into())
        );
    }
}
