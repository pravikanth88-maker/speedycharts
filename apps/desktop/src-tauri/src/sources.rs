//! Data-source commands: Zerodha Kite (keys, daily login, search, history) and the NSE
//! and MCX bhavcopy importers. Long jobs run off the UI thread and report progress as
//! `data-progress` events; live Kite quotes arrive as `kite-live` events. Keys and tokens stay in the OS keychain: none of these
//! commands returns or logs them.

use chrono::NaiveDate;
use serde::Serialize;
use speedycharts_adapters::{kite, mcx, nse, ticker};
use speedycharts_store::{ParquetBarStore, default_root};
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
}

#[derive(Clone, Serialize)]
struct Progress {
    task: &'static str,
    text: String,
}

fn progress(app: &AppHandle, task: &'static str, text: String) {
    let _ = app.emit("data-progress", Progress { task, text });
}

fn store() -> ParquetBarStore {
    ParquetBarStore::new(default_root())
}

fn ist_today() -> NaiveDate {
    (chrono::Utc::now() + chrono::Duration::seconds(speedycharts_adapters::IST)).date_naive()
}

fn date(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("bad date {s}"))
}

/// Run blocking work off the UI thread.
async fn blocking<T: Send + 'static>(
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
            kite::fetch_into(&store(), &mut client, inst, tf, from, to, &mut |a, b| {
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
                let ticker = ticker::Ticker::start(tokens, move |e| {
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
        let bars = kite::catch_up(&store(), &mut client, inst, &timeframe, ist_today())
            .map_err(|e| e.0)?;
        Ok(Response::new(crate::encode_bars(&bars)))
    })
    .await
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
        nse::import_range(&store(), seg, from, to, |d, i, n| {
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
        "nse" => nse::import_files(&store(), &files)
            .map(|s| Imported {
                files: s.files,
                series: s.series,
                bars: s.bars,
            })
            .map_err(|e| e.0),
        "mcx" => mcx::import_files(&store(), &files)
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
