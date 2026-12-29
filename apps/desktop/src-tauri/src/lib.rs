//! SpeedyCharts desktop shell: hosts the web app and gives it the local store.
//!
//! Commands (called from the web app with `invoke`):
//! - `store_list`: the stored series.
//! - `store_load`: one series as a binary block (see [`encode_bars`]), so a million
//!   bars cross into the page without JSON.
//! - `doc_*`: saved documents (drawings, layouts, watchlists, settings).
//! - Data sources ([`sources`]): Kite keys, login, search and history; NSE and MCX
//!   bhavcopy; APIs the user describes.
//! - The screener ([`screener`]).
//! - Updates ([`updates`]).

mod screener;
mod sources;
mod updates;

use serde::Serialize;
use speedycharts_store::{
    AppStore, BarStore, SeriesKey, SqliteAppStore, default_root, parquet_bytes,
};
use std::sync::Mutex;
use tauri::Manager;
use tauri::ipc::Response;

/// The bars: Parquet files, or ClickHouse where that is set up.
struct Store(Box<dyn BarStore + Send + Sync>);

/// Instruments, drawings, layouts and settings (SQLite), next to the bar files.
struct App(Mutex<SqliteAppStore>);

/// Kinds of document the web app may keep in the app store.
const DOC_KINDS: &[&str] = &[
    "drawings",
    "workspace",
    "layouts",
    "watchlists",
    "settings",
    "plans",
    "ivhistory",
    "analyses",
    "templates",
    "apis",
    "screens",
];

fn doc_kind(kind: &str) -> Result<&str, String> {
    DOC_KINDS
        .iter()
        .find(|k| **k == kind)
        .copied()
        .ok_or_else(|| format!("unknown document kind: {kind}"))
}

/// A saved document (JSON), if any: drawings of an instrument, a layout, a watchlist, …
#[tauri::command]
fn doc_get(
    app: tauri::State<'_, App>,
    kind: String,
    key: String,
) -> Result<Option<String>, String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.get(doc_kind(&kind)?, &key).map_err(|e| e.to_string())
}

/// Save a document (JSON).
#[tauri::command]
fn doc_put(
    app: tauri::State<'_, App>,
    kind: String,
    key: String,
    json: String,
) -> Result<(), String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.put(doc_kind(&kind)?, &key, &json)
        .map_err(|e| e.to_string())
}

const ANALYSIS_EXT: &str = "fcanalysis";
/// Larger files are not analyses.
const ANALYSIS_MAX: u64 = 64 << 20;

fn analysis_files(folder: &str) -> Result<Vec<std::path::PathBuf>, String> {
    let list = std::fs::read_dir(folder).map_err(|e| format!("analyses folder {folder}: {e}"))?;
    let mut files: Vec<_> = list
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == ANALYSIS_EXT) && p.is_file())
        .collect();
    files.sort();
    Ok(files)
}

/// The .fcanalysis files of the user's analyses folder, as [name, text] pairs.
#[tauri::command]
async fn analysis_folder_read(folder: String) -> Result<Vec<(String, String)>, String> {
    Ok(analysis_files(&folder)?
        .into_iter()
        .filter(|p| p.metadata().is_ok_and(|m| m.len() <= ANALYSIS_MAX))
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some((name, std::fs::read_to_string(&p).ok()?))
        })
        .collect())
}

/// Write one analysis into the folder; `name` is a plain .fcanalysis file name. An older
/// file of the same analysis (it was renamed) goes.
#[tauri::command]
async fn analysis_folder_write(folder: String, name: String, text: String) -> Result<(), String> {
    let path = std::path::Path::new(&folder).join(&name);
    let plain = std::path::Path::new(&name)
        .file_name()
        .is_some_and(|f| f == name.as_str());
    if !plain || path.extension().is_none_or(|x| x != ANALYSIS_EXT) {
        return Err(format!("bad analysis file name {name}"));
    }
    let id = analysis_id(&text).ok_or("this is not an analysis")?;
    // Written beside it first, so a crash never leaves half a file.
    let part = path.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, &path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    remove_analysis(&folder, &id, Some(&path))
}

#[tauri::command]
async fn analysis_folder_delete(folder: String, id: String) -> Result<(), String> {
    remove_analysis(&folder, &id, None)
}

fn analysis_id(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    (v["type"] == "speedycharts.analysis").then(|| v["id"].as_str().map(str::to_string))?
}

fn remove_analysis(folder: &str, id: &str, keep: Option<&std::path::Path>) -> Result<(), String> {
    for p in analysis_files(folder)? {
        let same =
            std::fs::read_to_string(&p).is_ok_and(|t| analysis_id(&t).as_deref() == Some(id));
        if same && keep != Some(p.as_path()) {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    Ok(())
}

/// Every document of a kind, as [key, json] pairs.
#[tauri::command]
fn doc_list(app: tauri::State<'_, App>, kind: String) -> Result<Vec<(String, String)>, String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.list(doc_kind(&kind)?).map_err(|e| e.to_string())
}

#[tauri::command]
fn doc_delete(app: tauri::State<'_, App>, kind: String, key: String) -> Result<(), String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.delete(doc_kind(&kind)?, &key).map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesEntry {
    source: String,
    instrument: String,
    timeframe: String,
    exchange: String,
    utc_offset_secs: i64,
    bars: usize,
    first: i64,
    last: i64,
}

#[tauri::command]
fn store_list(store: tauri::State<'_, Store>) -> Result<Vec<SeriesEntry>, String> {
    let list = store.0.list().map_err(|e| e.to_string())?;
    Ok(list
        .into_iter()
        .map(|s| SeriesEntry {
            source: s.key.source,
            instrument: s.key.instrument,
            timeframe: s.key.timeframe,
            exchange: s.meta.exchange,
            utc_offset_secs: s.meta.utc_offset_secs,
            bars: s.bars,
            first: s.first,
            last: s.last,
        })
        .collect())
}

/// Only its bars since `from` (UTC seconds), if given.
#[tauri::command(async)]
fn store_load(
    store: tauri::State<'_, Store>,
    source: String,
    instrument: String,
    timeframe: String,
    from: Option<i64>,
) -> Result<Response, String> {
    let key = SeriesKey::new(&source, &instrument, &timeframe);
    let bars = store.0.read(&key, from, None).map_err(|e| e.to_string())?;
    Ok(Response::new(encode_bars(&bars)))
}

/// A stored series as a Parquet file (bytes), for the web app to download.
#[tauri::command]
fn store_export_parquet(
    store: tauri::State<'_, Store>,
    source: String,
    instrument: String,
    timeframe: String,
) -> Result<Response, String> {
    let key = SeriesKey::new(&source, &instrument, &timeframe);
    let bars = store.0.read(&key, None, None).map_err(|e| e.to_string())?;
    let meta = store.0.meta(&key).map_err(|e| e.to_string())?;
    let bytes = parquet_bytes(&key, &meta, &bars).map_err(|e| e.to_string())?;
    Ok(Response::new(bytes))
}

/// `n` as little-endian u64, then six little-endian f64 columns of `n` values each:
/// time (seconds, UTC), open, high, low, close, volume.
fn encode_bars(b: &speedycharts_store::bars_model::Bars) -> Vec<u8> {
    let n = b.len();
    let mut out = Vec::with_capacity(8 + n * 48);
    out.extend_from_slice(&(n as u64).to_le_bytes());
    out.extend(b.time.iter().flat_map(|&t| (t as f64).to_le_bytes()));
    for col in [&b.open, &b.high, &b.low, &b.close, &b.volume] {
        out.extend(col.iter().flat_map(|v| v.to_le_bytes()));
    }
    out
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Store(
            speedycharts_store_clickhouse::open().expect("SPEEDYCHARTS_CLICKHOUSE is wrong"),
        ))
        .manage(sources::Sources::default())
        .manage(screener::Scans::default())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            store_list,
            store_load,
            store_export_parquet,
            doc_get,
            doc_put,
            doc_list,
            doc_delete,
            analysis_folder_read,
            analysis_folder_write,
            analysis_folder_delete,
            sources::kite_status,
            sources::kite_save_keys,
            sources::kite_login,
            sources::kite_login_cancel,
            sources::kite_logout,
            sources::kite_search,
            sources::kite_fetch,
            sources::kite_expiries,
            sources::kite_option_chain,
            sources::kite_live_set,
            sources::kite_catch_up,
            sources::api_has_key,
            sources::api_save_key,
            sources::api_forget_key,
            sources::api_try,
            sources::api_fetch,
            sources::api_cancel,
            screener::screen_run,
            screener::screen_stop,
            sources::flow_recording,
            sources::flow_record,
            sources::flow_list,
            sources::flow_load,
            sources::nse_download,
            sources::bhav_import,
            updates::update_info,
            updates::update_check,
            updates::update_install
        ])
        .setup(|app| {
            let root = default_root();
            std::fs::create_dir_all(&root)?;
            let db = SqliteAppStore::open(&root.join("app.sqlite"))?;
            app.manage(App(Mutex::new(db)));
            // SPEEDYCHARTS_BENCH=1 opens the frame-pacing bench (the window has no address bar).
            if std::env::var("SPEEDYCHARTS_BENCH").is_ok_and(|v| v == "1")
                && let Some(window) = app.get_webview_window("main")
            {
                let mut url = window.url()?;
                url.set_query(Some("bench=1"));
                window.navigate(url)?;
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting SpeedyCharts desktop")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<sources::Sources>().finish();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_layout() {
        let mut b = speedycharts_store::bars_model::Bars::default();
        b.push(10, 1.0, 2.0, 0.5, 1.5, 100.0);
        b.push(20, 1.5, 2.5, 1.0, 2.0, 200.0);
        let bytes = encode_bars(&b);
        assert_eq!(bytes.len(), 8 + 2 * 48);
        assert_eq!(u64::from_le_bytes(bytes[..8].try_into().unwrap()), 2);
        let f = |i: usize| f64::from_le_bytes(bytes[8 + i * 8..16 + i * 8].try_into().unwrap());
        assert_eq!((f(0), f(1)), (10.0, 20.0)); // time
        assert_eq!((f(8), f(9)), (1.5, 2.0)); // close
        assert_eq!(f(11), 200.0); // volume
    }
}
