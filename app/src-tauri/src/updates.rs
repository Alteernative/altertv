use crate::{AppState, Res};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Error, Update, Updater, UpdaterExt};

#[derive(Default)]
pub(crate) struct Pending(Mutex<Option<Update>>);

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateInfo {
    version: String,
    current: String,
    notes: Option<String>,
    date: Option<i64>,
}

#[derive(Serialize, Clone)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

fn updater(app: &AppHandle) -> Res<Updater> {
    let h = app.clone();
    app.updater_builder()
        .on_before_exit(move || {
            if let Some(p) = h.try_state::<AppState>().and_then(|s| s.player.get().cloned()) {
                crate::shutdown_player(p);
            }
        })
        .build()
        .map_err(|e| e.to_string())
}

fn check_error(e: Error) -> String {
    match e {
        Error::Reqwest(_) | Error::Network(_) => "Couldn't reach the update server. Check your internet connection.".into(),
        Error::ReleaseNotFound => "No release was found.".into(),
        e => format!("Couldn't check for updates: {}.", e.to_string().trim_end_matches('.')),
    }
}

fn install_error(e: Error) -> String {
    match e {
        Error::Reqwest(_) | Error::Network(_) => "The download was interrupted. Check your internet connection and try again.".into(),
        Error::Minisign(_) => "The download didn't match AlterTV's signature, so it wasn't installed.".into(),
        e => format!("The update couldn't be installed: {}.", e.to_string().trim_end_matches('.')),
    }
}

fn recording(app: &AppHandle) -> bool {
    app.try_state::<AppState>().and_then(|s| s.active_rec.lock().ok().map(|a| a.is_some())).unwrap_or(false)
}

#[tauri::command]
pub(crate) async fn check_update(app: AppHandle, pending: State<'_, Pending>) -> Res<Option<UpdateInfo>> {
    let update = updater(&app)?.check().await.map_err(check_error)?;
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
        date: u.date.map(|d| d.unix_timestamp()),
    });
    *pending.0.lock().map_err(|_| "lock")? = update;
    Ok(info)
}

#[tauri::command]
pub(crate) async fn install_update(app: AppHandle, pending: State<'_, Pending>) -> Res<()> {
    if app.try_state::<AppState>().is_some_and(|s| s.dev.data_dir.is_some()) {
        return Err("This copy was started by a developer launcher. Install the update from the Releases page instead.".into());
    }
    if recording(&app) {
        return Err("A recording is in progress. Install the update after it ends.".into());
    }
    let update = pending.0.lock().map_err(|_| "lock")?.clone().ok_or("No update is ready. Check for updates again.")?;
    let mut downloaded = 0u64;
    let h = app.clone();
    let bytes = update
        .download(
            |n, total| {
                downloaded += n as u64;
                let _ = h.emit("update-progress", Progress { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(install_error)?;
    if recording(&app) {
        return Err("A recording started during the download. Install the update after it ends.".into());
    }
    let _ = app.emit("update-installing", ());
    update.install(bytes).map_err(install_error)?;
    app.restart();
}
