//! SpeedyCharts desktop shell. In M0 it only hosts the web app; native data access
//! (DuckDB/SQLite store, feeds) arrives in later milestones. See docs/ROADMAP.md.

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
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
