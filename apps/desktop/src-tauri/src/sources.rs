//! Data-source commands: Zerodha Kite (keys, daily login, search, history) and the NSE
//! and MCX bhavcopy importers. Long jobs run off the UI thread and report progress as
//! `data-progress` events. Keys and tokens stay in the OS keychain: none of these
//! commands returns or logs them.

use chrono::NaiveDate;
use serde::Serialize;
use speedycharts_adapters::{kite, mcx, nse};
use speedycharts_store::{ParquetBarStore, default_root};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

/// Today's Kite instrument list (fetched once a day), and the login's cancel switch.
#[derive(Default)]
pub struct Sources {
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
