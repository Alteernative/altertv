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
    needs: Option<String>,
}

#[derive(Serialize, Clone)]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

type SystemVersion = (i64, i64, i64);

fn system_version(text: &str) -> Option<SystemVersion> {
    let parts: Vec<i64> = text.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let part = |i: usize| parts.get(i).copied().unwrap_or(0);
    (1..=3).contains(&parts.len()).then(|| (part(0), part(1), part(2)))
}

fn missing_system(manifest: &serde_json::Value, running: Option<SystemVersion>) -> Res<Option<String>> {
    let (Some(running), Some(minimum)) = (running, manifest.get("minimum_macos")) else { return Ok(None) };
    let text = minimum.as_str().unwrap_or_default();
    let needed = system_version(text).ok_or("Couldn't check for updates: the update doesn't say which macOS it needs.")?;
    Ok((running < needed).then(|| format!("macOS {}", text.trim_end_matches(".0"))))
}

#[cfg(target_os = "macos")]
fn running_macos() -> Option<SystemVersion> {
    let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    Some((v.majorVersion as i64, v.minorVersion as i64, v.patchVersion as i64))
}

#[cfg(not(target_os = "macos"))]
fn running_macos() -> Option<SystemVersion> {
    None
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
    let needs = match &update {
        Some(u) => missing_system(&u.raw_json, running_macos())?,
        None => None,
    };
    let info = update.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
        date: u.date.map(|d| d.unix_timestamp()),
        needs: needs.clone(),
    });
    *pending.0.lock().map_err(|_| "lock")? = update.filter(|_| needs.is_none());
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_update_is_held_back_only_from_a_system_that_is_too_old() {
        let manifest = json!({ "version": "0.7.0", "minimum_macos": "15.0" });
        for old in [(11, 0, 0), (14, 7, 1)] {
            assert_eq!(missing_system(&manifest, Some(old)).unwrap().as_deref(), Some("macOS 15"));
        }
        for fine in [Some((15, 0, 0)), Some((26, 1, 0)), None] {
            assert_eq!(missing_system(&manifest, fine).unwrap(), None);
        }
        assert_eq!(missing_system(&json!({ "version": "0.6.9" }), Some((11, 0, 0))).unwrap(), None);
    }

    #[test]
    fn an_unreadable_minimum_is_an_error_not_an_offer() {
        for bad in [json!("soon"), json!(15), json!(""), json!("15.0.0.1")] {
            assert!(missing_system(&json!({ "minimum_macos": bad }), Some((26, 0, 0))).is_err());
        }
    }
}
