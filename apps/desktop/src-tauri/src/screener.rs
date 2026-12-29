//! The screener's commands ([`speedycharts_screen`]). A scan runs off the UI thread and
//! reports how far it is as `screen-progress` events.

use crate::sources::{blocking, store};
use speedycharts_screen::{Outcome, Request, screen};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};

/// The number of the newest scan: a new one, or a stop, ends those before it.
#[derive(Default)]
pub struct Scans(AtomicU64);

#[tauri::command]
pub async fn screen_run(app: AppHandle, request: Request) -> Result<Outcome, String> {
    let mine = app.state::<Scans>().0.fetch_add(1, Ordering::Relaxed) + 1;
    blocking(move || {
        let scans = app.state::<Scans>();
        screen(
            &*store()?,
            &request,
            &|| scans.0.load(Ordering::Relaxed) != mine,
            &mut |done, total| {
                let _ = app.emit("screen-progress", (done, total));
            },
        )
    })
    .await
}

#[tauri::command]
pub fn screen_stop(scans: State<'_, Scans>) {
    scans.0.fetch_add(1, Ordering::Relaxed);
}
