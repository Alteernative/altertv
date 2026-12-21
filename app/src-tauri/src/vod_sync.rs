//! Daily download of the full movie and series catalogue of each Xtream source.
//!
//! With the whole catalogue saved, every category opens without a request and search
//! finds any title, not only those from categories already opened.
//!
//! Kept light on the provider: one request for all movies and one for all series
//! (compressed, about 15 MB together on a large provider), at most once a day per
//! source, a minute apart, never during a playlist refresh, and after a failure no
//! new attempt for six hours. An empty answer never replaces saved lists.

use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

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
            if s.importing.lock().map(|g| g.contains(&id)).unwrap_or(true) {
                continue;
            }
            if !first {
                std::thread::sleep(BETWEEN);
            }
            first = false;
            let _ = s.db.set_setting(&try_key, &now().to_string());
            match sync(&s, id, kind) {
                Ok(n) => {
                    let _ = s.db.set_setting(&ok_key, &now().to_string());
                    println!("[vod] catalogue saved: {n} {}", kind.as_str());
                    let _ = app.emit("vod-synced", kind.as_str());
                }
                Err(e) => eprintln!("[vod] catalogue download failed ({}): {e}", kind.as_str()),
            }
        }
    }
}

fn sync(s: &AppState, id: i64, kind: vod::Kind) -> Result<usize, String> {
    let src = source_addr(s, id)?;
    let fetch = s.fetcher()?;
    let items = vod::fetch_all(fetch.as_ref(), &src.addr, kind)?;
    if items.is_empty() {
        return Err("the provider returned an empty catalogue; keeping the saved lists".into());
    }
    let mut c = db::open(&s.db.path).map_err(|e| e.to_string())?;
    vod::write_all(&mut c, id, kind, &items).map_err(|e| e.to_string())
}
