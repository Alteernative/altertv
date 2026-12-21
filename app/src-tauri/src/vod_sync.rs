//! Daily download of the full movie and series catalogue of each Xtream source.
//!
//! With the whole catalogue saved, every category opens without a request and search
//! finds any title, not only those from categories already opened.
//!
//! Kept light on the provider: one request for all movies and one for all series
//! (compressed, about 15 MB together on a large provider), at most once a day per
//! source, a minute apart, never while that playlist is refreshing, and after a failure
//! no new attempt for six hours. An empty answer never replaces saved lists.
//!
//! "Refresh all" in Settings downloads the catalogue too (import::refresh). Only one
//! refresh of a playlist runs at a time: the daily download claims the same
//! `importing` slot as the Settings buttons, which are refused while it runs.

use std::time::Duration;

use rusqlite::{params, Connection};
use tauri::{AppHandle, Emitter, Manager};

use crate::import::{fetch::Fetch, Progress, SourceRow};
use crate::{db, now, source_addr, vod, AppState};

const EVERY: i64 = 24 * 3600;
const RETRY_AFTER: i64 = 6 * 3600;
const START_DELAY: Duration = Duration::from_secs(90);
const BETWEEN: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(3600);

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(START_DELAY);
        loop {
            run_due(&app);
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

fn run_due(app: &AppHandle) {
    let Some(s) = app.try_state::<AppState>() else { return };
    let ids: Vec<i64> = s
        .db
        .with(|c| {
            let mut st = c.prepare("SELECT id FROM sources WHERE kind='xtream' ORDER BY id")?;
            let v = st.query_map([], |r| r.get(0))?.collect();
            v
        })
        .unwrap_or_default();
    let mut first = true;
    for id in ids {
        for kind in [vod::Kind::Movie, vod::Kind::Series] {
            let ok_key = format!("vod_sync_ok_{id}_{}", kind.as_str());
            let try_key = format!("vod_sync_try_{id}_{}", kind.as_str());
            let last = |k: &str| s.db.setting(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            if now() - last(&ok_key) < EVERY || now() - last(&try_key) < RETRY_AFTER {
                continue;
            }
            if !first {
                std::thread::sleep(BETWEEN);
            }
            // Claim the playlist's refresh slot; skip if a Settings refresh holds it.
            if !s.importing.lock().map(|mut g| g.insert(id)).unwrap_or(false) {
                continue;
            }
            // "Refresh all" may have downloaded it while this thread waited.
            if now() - last(&ok_key) < EVERY {
                if let Ok(mut g) = s.importing.lock() {
                    g.remove(&id);
                }
                continue;
            }
            first = false;
            let _ = s.db.set_setting(&try_key, &now().to_string());
            let _ = app.emit("import-progress", Progress { source_id: id, stage: "vod", done: 0, message: label(kind) });
            let r = sync(&s, id, kind);
            if let Ok(mut g) = s.importing.lock() {
                g.remove(&id);
            }
            match &r {
                Ok(n) => println!("[vod] catalogue saved: {n} {}", kind.as_str()),
                Err(e) => eprintln!("[vod] catalogue download failed ({}): {e}", kind.as_str()),
            }
            let _ = app.emit("vod-synced", serde_json::json!({ "sourceId": id, "kind": kind.as_str(), "ok": r.is_ok() }));
        }
    }
}

pub fn label(kind: vod::Kind) -> String {
    match kind {
        vod::Kind::Movie => "Downloading the movie catalogue".into(),
        vod::Kind::Series => "Downloading the series catalogue".into(),
    }
}

/// Downloads and saves one catalogue, then records when it succeeded. Shared with
/// "Refresh all".
pub fn download(c: &mut Connection, fetch: &dyn Fetch, src: &SourceRow, kind: vod::Kind) -> Result<usize, String> {
    let items = vod::fetch_all(fetch, &src.addr, kind)?;
    if items.is_empty() {
        return Err("the provider returned an empty catalogue; keeping the saved lists".into());
    }
    let n = vod::write_all(c, src.id, kind, &items).map_err(|e| e.to_string())?;
    c.execute(
        "INSERT INTO settings(k,v) VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v",
        params![format!("vod_sync_ok_{}_{}", src.id, kind.as_str()), now().to_string()],
    )
    .map_err(|e| e.to_string())?;
    Ok(n)
}

fn sync(s: &AppState, id: i64, kind: vod::Kind) -> Result<usize, String> {
    let src = source_addr(s, id)?;
    let fetch = s.fetcher()?;
    let mut c = db::open(&s.db.path).map_err(|e| e.to_string())?;
    download(&mut c, fetch.as_ref(), &src, kind)
}
