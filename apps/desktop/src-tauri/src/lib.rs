//! SpeedyCharts desktop shell: hosts the web app and gives it the local store.
//!
//! Commands (called from the web app with `invoke`):
//! - `store_list`: the stored series.
//! - `store_load`: one series as a binary block (see [`encode_bars`]), so a million
//!   bars cross into the page without JSON.

use serde::Serialize;
use speedycharts_store::{
    AppStore, BarStore, ParquetBarStore, SeriesKey, SqliteAppStore, default_root,
};
use std::sync::Mutex;
use tauri::Manager;
use tauri::ipc::Response;

struct Store(ParquetBarStore);

/// Instruments, drawings, layouts and settings (SQLite), next to the bar files.
struct App(Mutex<SqliteAppStore>);

/// Saved drawings of an instrument (JSON), if any.
#[tauri::command]
fn drawings_get(app: tauri::State<'_, App>, key: String) -> Result<Option<String>, String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.get("drawings", &key).map_err(|e| e.to_string())
}

/// Save an instrument's drawings (JSON).
#[tauri::command]
fn drawings_put(app: tauri::State<'_, App>, key: String, json: String) -> Result<(), String> {
    let db = app.0.lock().map_err(|e| e.to_string())?;
    db.put("drawings", &key, &json).map_err(|e| e.to_string())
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

#[tauri::command]
fn store_load(
    store: tauri::State<'_, Store>,
    source: String,
    instrument: String,
    timeframe: String,
) -> Result<Response, String> {
    let key = SeriesKey::new(&source, &instrument, &timeframe);
    let bars = store.0.read(&key, None, None).map_err(|e| e.to_string())?;
    Ok(Response::new(encode_bars(&bars)))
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
        .manage(Store(ParquetBarStore::new(default_root())))
        .invoke_handler(tauri::generate_handler![
            store_list,
            store_load,
            drawings_get,
            drawings_put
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
        .run(tauri::generate_context!())
        .expect("error while running SpeedyCharts desktop");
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
