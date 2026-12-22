//! Updates from the project's GitHub releases, only when asked: the app never checks by
//! itself. A release is accepted only if it is signed with the key whose public half was
//! built in (`SPEEDYCHARTS_UPDATE_KEY`, see docs/RELEASING.md); a build without one, such as
//! your own, offers no updates.

use crate::sources::Sources;
use serde::Serialize;
use tauri::Manager;
use tauri_plugin_updater::{Update, UpdaterExt};

const PUBLIC_KEY: Option<&str> = option_env!("SPEEDYCHARTS_UPDATE_KEY");

#[derive(Serialize)]
pub struct Available {
    version: String,
    notes: Option<String>,
}

#[derive(Serialize)]
pub struct Updates {
    /// The version running now.
    current: String,
    /// Whether this build can update itself.
    supported: bool,
}

async fn find(app: &tauri::AppHandle) -> Result<Option<Update>, String> {
    let key = PUBLIC_KEY
        .filter(|k| !k.is_empty())
        .ok_or("this build does not update itself")?;
    let handle = app.clone();
    app.updater_builder()
        .pubkey(key)
        // Windows ends the app to run the installer: close the recordings first.
        .on_before_exit(move || handle.state::<Sources>().finish())
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_info(app: tauri::AppHandle) -> Updates {
    Updates {
        current: app.package_info().version.to_string(),
        supported: PUBLIC_KEY.is_some_and(|k| !k.is_empty()),
    }
}

/// The newer release, if there is one.
#[tauri::command]
pub async fn update_check(app: tauri::AppHandle) -> Result<Option<Available>, String> {
    Ok(find(&app).await?.map(|u| Available {
        version: u.version.clone(),
        notes: u.body.clone(),
    }))
}

/// Download, check and install the version the user agreed to, then restart.
#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, version: String) -> Result<(), String> {
    let update = find(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or("that version is no longer offered; check again")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.state::<Sources>().finish();
    app.restart()
}
