mod catalog;
mod catchup;
mod guide;
mod recording;
mod db;
mod images;
mod import;
mod names;
mod player;
mod search;
mod urls;
mod redact;
mod vod;
mod vod_sync;
mod updates;
mod guard;
mod net;
mod tracks;
mod ts;
mod account;
mod transfer;
mod auto_refresh;
#[cfg(test)]
mod cached_import_test;

use catalog::{EpgKey, GroupRef, Reminder};
use db::Db;
use import::fetch::{Fetch, FileFetch, HttpFetch};
use player::{Player, PlayerConfig};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

const USER_AGENT: &str = "AlterTV";

struct DevConfig {
    data_dir: Option<PathBuf>,
    stream_override: Option<String>,
    vod_override: Option<String>,
    allow_network: bool,
    clock: Option<String>,
    auto_refresh: bool,
}

impl DevConfig {
    fn from_env() -> Self {
        let p = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
        DevConfig {
            data_dir: p("IPTV_DEV_DATA").map(PathBuf::from),
            stream_override: p("IPTV_DEV_STREAM"),
            vod_override: p("IPTV_DEV_VOD_STREAM"),
            clock: p("IPTV_DEV_CLOCK"),
            allow_network: !cfg!(debug_assertions) || p("IPTV_ALLOW_NETWORK").as_deref() == Some("1"),
            auto_refresh: p("IPTV_DEV_AUTO_REFRESH").as_deref() == Some("1"),
        }
    }
}

pub(crate) struct AppState {
    pub(crate) db: Arc<Db>,
    player: OnceLock<Arc<Player>>,
    pub(crate) active_rec: Mutex<Option<recording::Active>>,
    pub(crate) scheduled_start: Mutex<()>,
    pub(crate) now_playing: Mutex<Option<recording::Playing>>,
    pub(crate) stream_source: Mutex<[Option<i64>; 2]>,
    dev: DevConfig,
    importing: Mutex<HashSet<i64>>,
    transfers: Mutex<HashMap<i64, Arc<transfer::Transfer>>>,
    http: OnceLock<Arc<HttpFetch>>,
    vod_fetch: Mutex<()>,
    vod_want: Mutex<Option<(i64, &'static str, i64)>>,
    clock_offset: i64,
}

impl AppState {
    pub(crate) fn claim(&self, app: &AppHandle, id: i64) -> bool {
        let claimed = self.importing.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
        if claimed {
            let _ = app.emit("sources-changed", id);
        }
        claimed
    }

    pub(crate) fn release(&self, app: &AppHandle, id: i64) {
        if self.importing.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
            let _ = app.emit("sources-changed", id);
        }
    }
}

fn clock_offset(spec: Option<&str>, real_now: i64, guide: Option<(i64, i64)>) -> i64 {
    match spec {
        None => 0,
        Some("auto") => match guide {
            Some((from, to)) if to - from > 86400 && (real_now < from + 43200 || real_now > to - 43200) => (from + to) / 2 - real_now,
            _ => 0,
        },
        Some(t) => t.trim().parse::<i64>().map(|t| t - real_now).unwrap_or(0),
    }
}

impl AppState {
    pub(crate) fn fetcher(&self) -> Result<Arc<dyn Fetch>, String> {
        if let Some(d) = &self.dev.data_dir {
            return Ok(Arc::new(FileFetch { dir: d.clone() }));
        }
        if !self.dev.allow_network {
            return Err("network access is disabled in dev builds (set IPTV_DEV_DATA, or IPTV_ALLOW_NETWORK=1)".into());
        }
        Ok(self.http.get_or_init(|| Arc::new(HttpFetch::new(USER_AGENT))).clone())
    }

    pub(crate) fn auto_refresh_allowed(&self) -> bool {
        match &self.dev.data_dir {
            Some(_) => self.dev.auto_refresh,
            None => self.dev.allow_network,
        }
    }

    fn transfer(&self, id: i64) -> Option<Arc<transfer::Transfer>> {
        self.transfers.lock().ok()?.get(&id).cloned()
    }

    pub(crate) fn offline_streams(&self) -> bool {
        self.dev.data_dir.is_some() && self.dev.stream_override.is_some()
    }

    pub(crate) fn account_fetcher(&self) -> Result<Arc<dyn Fetch>, String> {
        if self.dev.data_dir.is_none() || self.offline_streams() {
            return self.fetcher();
        }
        if !self.dev.allow_network {
            return Err("network access is disabled in dev builds (set IPTV_ALLOW_NETWORK=1)".into());
        }
        Ok(self.http.get_or_init(|| Arc::new(HttpFetch::new(USER_AGENT))).clone())
    }

    pub(crate) fn playable(&self, url: String) -> Result<String, String> {
        self.playable_as(url, false)
    }

    fn playable_as(&self, url: String, vod: bool) -> Result<String, String> {
        if vod {
            if let Some(o) = &self.dev.vod_override {
                return Ok(o.clone());
            }
        }
        if let Some(o) = &self.dev.stream_override {
            return Ok(o.clone());
        }
        if !self.dev.allow_network {
            return Err("provider streams are disabled in dev builds (set IPTV_DEV_STREAM, or IPTV_ALLOW_NETWORK=1)".into());
        }
        guard::stream_url(&url)?;
        Ok(url)
    }

    pub(crate) fn player(&self) -> Result<&Arc<Player>, String> {
        self.player.get().ok_or_else(|| "player not ready".into())
    }
}

pub(crate) type Res<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    dev_data: Option<String>,
    stream_override: Option<String>,
    allow_network: bool,
    clock_offset: i64,
    player_ready: bool,
    player_error: Option<String>,
}

static PLAYER_ERROR: OnceLock<String> = OnceLock::new();

#[cfg(test)]
mod clock_tests {
    use super::clock_offset;

    #[test]
    fn shifts_only_outside_the_guide() {
        let g = Some((1_000_000, 1_600_000));
        assert_eq!(clock_offset(None, 2_000_000, g), 0);
        assert_eq!(clock_offset(Some("auto"), 1_300_000, g), 0);
        assert_eq!(clock_offset(Some("auto"), 2_000_000, g), 1_300_000 - 2_000_000);
        assert_eq!(clock_offset(Some("auto"), 2_000_000, None), 0);
        assert_eq!(clock_offset(Some("1500000"), 2_000_000, g), -500_000);
    }
}

#[tauri::command]
fn app_info(app: AppHandle, s: State<AppState>) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        dev_data: s.dev.data_dir.as_ref().map(|d| d.display().to_string()),
        stream_override: s.dev.stream_override.clone(),
        allow_network: s.dev.allow_network,
        clock_offset: s.clock_offset,
        player_ready: s.player.get().is_some(),
        player_error: PLAYER_ERROR.get().cloned(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceInfo {
    id: i64,
    kind: String,
    name: String,
    host: String,
    last_refresh: Option<i64>,
    last_epg: Option<i64>,
    last_vod: Option<i64>,
    info: Option<serde_json::Value>,
    groups: i64,
    channels: i64,
    programmes: i64,
    catchup: i64,
    importing: bool,
    paused: bool,
    guide_until: Option<i64>,
    auto: auto_refresh::Schedule,
}

fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.rsplit('@').next().unwrap_or("").to_string()
}

fn check_source(src: &NewSource) -> Res<()> {
    guard::web_url(src.url.trim()).map_err(|e| format!("Playlist address: {e}"))?;
    if let Some(e) = src.epg_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        guard::web_url(e).map_err(|e| format!("EPG address: {e}"))?;
    }
    redact::remember([src.username.as_deref().unwrap_or(""), src.password.as_deref().unwrap_or("")]);
    redact::remember_url(src.url.trim());
    Ok(())
}

fn remember_secrets(db: &Db) {
    let rows: Vec<(String, String, String)> = db
        .with(|c| {
            let mut st = c.prepare("SELECT url, coalesce(username, ''), coalesce(password, '') FROM sources")?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect();
            v
        })
        .unwrap_or_default();
    for (url, u, p) in rows {
        redact::remember([u.as_str(), p.as_str()]);
        redact::remember_url(&url);
    }
}

#[tauri::command(async)]
fn list_sources(s: State<AppState>) -> Res<Vec<SourceInfo>> {
    let busy = s.importing.lock().map(|g| g.clone()).unwrap_or_default();
    let paused: HashSet<i64> = s.transfers.lock().map(|g| g.iter().filter(|(_, t)| t.paused()).map(|(id, _)| *id).collect()).unwrap_or_default();
    s.db.with(|c| {
        let mut st = c.prepare(
            "SELECT id, kind, name, url, last_refresh, last_epg, info,
               (SELECT count(*) FROM groups g WHERE g.source_id=s.id),
               (SELECT count(*) FROM channels c WHERE c.source_id=s.id),
               (SELECT count(*) FROM programmes p WHERE p.source_id=s.id AND p.gen=s.epg_gen),
               (SELECT count(*) FROM channels c WHERE c.source_id=s.id AND c.archive_days>0),
               (SELECT CASE WHEN count(*)=2 THEN min(CAST(v AS INTEGER)) END FROM settings
                  WHERE k IN ('vod_sync_ok_'||s.id||'_movie', 'vod_sync_ok_'||s.id||'_series'))
             FROM sources s ORDER BY id",
        )?;
        let v = st
            .query_map([], |r| {
                let info: Option<String> = r.get(6)?;
                let id: i64 = r.get(0)?;
                Ok(SourceInfo {
                    id,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                    host: host_of(&r.get::<_, String>(3)?),
                    last_refresh: r.get(4)?,
                    last_epg: r.get(5)?,
                    last_vod: r.get(11)?,
                    info: info.and_then(|i| serde_json::from_str::<serde_json::Value>(&i).ok()).map(|mut v| {
                        if let Some(o) = v.as_object_mut() {
                            o.remove("password");
                            o.remove("username");
                        }
                        v
                    }),
                    groups: r.get(7)?,
                    channels: r.get(8)?,
                    programmes: r.get(9)?,
                    catchup: r.get(10)?,
                    importing: busy.contains(&id),
                    paused: paused.contains(&id),
                    guide_until: None,
                    auto: auto_refresh::Schedule::default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<SourceInfo>>>();
        let mut v = v?;
        for src in &mut v {
            src.guide_until = auto_refresh::guide_until(c, src.id)?;
            src.auto = auto_refresh::schedule(c, src.id, now())?;
        }
        Ok(v)
    })
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct NewSource {
    kind: String,
    name: String,
    url: String,
    username: Option<String>,
    password: Option<String>,
    epg_url: Option<String>,
}

#[tauri::command(async)]
fn add_source(app: AppHandle, s: State<AppState>, src: NewSource) -> Res<i64> {
    if src.kind != "xtream" && src.kind != "m3u" {
        return Err("kind must be xtream or m3u".into());
    }
    if src.url.trim().is_empty() {
        return Err("URL is required".into());
    }
    check_source(&src)?;
    let id = s.db.write(|c| {
        c.execute(
            "INSERT INTO sources(kind, name, url, username, password, epg_url) VALUES(?,?,?,?,?,?)",
            params![src.kind, src.name, src.url.trim(), src.username, src.password, src.epg_url.filter(|u| !u.trim().is_empty())],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    start_refresh(&app, &s, id, true)?;
    Ok(id)
}

#[tauri::command(async)]
fn get_source_for_edit(s: State<AppState>, id: i64) -> Res<NewSource> {
    s.db.with(|c| {
        c.query_row(
            "SELECT kind, name, url, coalesce(username, ''), coalesce(password, ''), coalesce(epg_url, '') FROM sources WHERE id=?",
            [id],
            |r| {
                Ok(NewSource {
                    kind: r.get(0)?,
                    name: r.get(1)?,
                    url: r.get(2)?,
                    username: Some(r.get(3)?),
                    password: Some(String::new()),
                    epg_url: Some(r.get(5)?),
                })
            },
        )
    })
}

#[tauri::command(async)]
fn update_source(app: AppHandle, s: State<AppState>, id: i64, src: NewSource) -> Res<()> {
    if src.url.trim().is_empty() {
        return Err("URL is required".into());
    }
    check_source(&src)?;
    s.db.write(|c| {
        c.execute(
            "UPDATE sources SET name=?, url=?, username=?, password=coalesce(?, password), epg_url=? WHERE id=?",
            params![
                if src.name.trim().is_empty() { "Playlist" } else { src.name.trim() },
                src.url.trim(),
                src.username.filter(|v| !v.is_empty()),
                src.password.as_deref().filter(|v| !v.is_empty()),
                src.epg_url.as_deref().filter(|u| !u.trim().is_empty()),
                id
            ],
        )
    })?;
    start_refresh(&app, &s, id, true)
}

fn purge_guides(app: &AppHandle, only: Option<i64>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(st) = app.try_state::<AppState>() else { return };
        let c = match db::open(&st.db.path) {
            Ok(c) => c,
            Err(e) => return eprintln!("[guide] cleanup skipped: {e}"),
        };
        let ids = match only {
            Some(id) => vec![id],
            None => match guide::sources_with_programmes(&c) {
                Ok(v) => v,
                Err(e) => return eprintln!("[guide] cleanup skipped: {e}"),
            },
        };
        for id in ids {
            if !st.claim(&app, id) {
                continue;
            }
            if let Err(e) = guide::purge(&c, id) {
                eprintln!("[guide] could not remove old programmes of source {id}: {e}");
            }
            st.release(&app, id);
        }
    });
}

#[tauri::command(async)]
fn delete_source(app: AppHandle, s: State<AppState>, id: i64) -> Res<()> {
    if !s.claim(&app, id) {
        return Err("this playlist is refreshing; remove it when the refresh has finished".into());
    }
    let r = (|| {
        let _vod = s.vod_fetch.lock().map_err(|_| "lock")?;
        let recording = s.active_rec.lock().map_err(|_| "lock")?.as_ref().is_some_and(|a| a.source_id == id);
        if recording {
            return Err("a recording from this playlist is running; stop it first".to_string());
        }
        s.db.write(|c| catalog::delete_source(c, id))
    })();
    s.release(&app, id);
    if r.is_ok() {
        purge_guides(&app, Some(id));
    }
    r
}

fn playback(app: &AppHandle) -> transfer::Playback {
    let Some(s) = app.try_state::<AppState>() else { return transfer::Playback::default() };
    let Ok(p) = s.player() else { return transfer::Playback::default() };
    let recording = s.active_rec.lock().map(|g| g.is_some()).unwrap_or(false);
    let playing = recording || p.get("idle-active").as_deref() == Some("no");
    transfer::Playback {
        playing,
        stalled: playing && p.get("paused-for-cache").as_deref() == Some("yes"),
        cache_secs: p.get("demuxer-cache-duration").and_then(|v| v.parse().ok()),
    }
}

pub(crate) fn run_refresh(app: &AppHandle, id: i64, parts: import::Parts, auto: bool) {
    let Some(s) = app.try_state::<AppState>() else { return };
    let fetch = match s.fetcher() {
        Ok(f) => f,
        Err(e) => {
            s.release(app, id);
            let _ = app.emit("import-done", serde_json::json!({ "sourceId": id, "ok": false, "error": e, "auto": auto }));
            return;
        }
    };
    let h = app.clone();
    let t = transfer::Transfer::new(move || playback(&h));
    if let Ok(mut g) = s.transfers.lock() {
        g.insert(id, t.clone());
    }
    let last: Arc<Mutex<Option<import::Progress>>> = Arc::new(Mutex::new(None));
    let running = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let ticker = {
        let (app, t, last, running) = (app.clone(), t.clone(), last.clone(), running.clone());
        std::thread::spawn(move || {
            while running.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(400));
                let mut g = last.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(p) = g.as_mut().filter(|p| p.download && p.done != t.bytes()) {
                    let size = t.size();
                    p.done = t.bytes();
                    p.total = size.map(|s| s.0);
                    p.estimated = size.is_some_and(|s| s.1);
                    let _ = app.emit("import-progress", p.clone());
                }
            }
        })
    };
    let emit = |p: import::Progress| {
        *last.lock().unwrap_or_else(|e| e.into_inner()) = Some(p.clone());
        let _ = app.emit("import-progress", p);
    };
    let once = || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| import::refresh_parts(&s.db.path, id, parts, fetch.as_ref(), &emit, Some(&t))))
            .unwrap_or_else(|_| Err("the import stopped unexpectedly".into()))
    };
    let mut r = once();
    if r.is_err() && t.was_paused() {
        t.forget_pause();
        r = once();
    }
    running.store(false, std::sync::atomic::Ordering::SeqCst);
    let _ = ticker.join();
    if let Ok(mut g) = s.transfers.lock() {
        g.remove(&id);
    }
    let after = match &r {
        Ok(_) => s.db.write(|c| auto_refresh::succeeded(c, id, parts)).map(|_| None),
        Err(e) if auto => s.db.write(|c| auto_refresh::failed(c, id, e)).map(Some),
        Err(_) => Ok(None),
    };
    let retry_at = after.unwrap_or_else(|e| {
        eprintln!("[refresh] could not save the schedule of source {id}: {e}");
        None
    });
    s.release(app, id);
    let payload = match r {
        Ok(sum) => serde_json::json!({ "sourceId": id, "ok": true, "summary": sum, "auto": auto }),
        Err(e) => serde_json::json!({ "sourceId": id, "ok": false, "error": e, "auto": auto, "retryAt": retry_at }),
    };
    let _ = app.emit("import-done", payload);
}

fn start_parts(app: &AppHandle, s: &AppState, id: i64, parts: import::Parts, auto: bool) -> Res<()> {
    if !s.claim(app, id) {
        return Err("this source is already refreshing".into());
    }
    if let Err(e) = s.fetcher() {
        s.release(app, id);
        return Err(e);
    }
    let app = app.clone();
    std::thread::spawn(move || run_refresh(&app, id, parts, auto));
    Ok(())
}

fn start_refresh(app: &AppHandle, s: &AppState, id: i64, with_epg: bool) -> Res<()> {
    start_parts(app, s, id, import::Parts { channels: true, guide: with_epg, catalogue: with_epg }, false)
}

#[tauri::command(async)]
fn update_now(app: AppHandle, s: State<AppState>, id: i64) -> Res<()> {
    let f = s.db.with(|c| auto_refresh::facts(c, id, now()))?;
    let channels = auto_refresh::due(&auto_refresh::Facts { retry_at: None, ..f }).is_some_and(|p| p.channels) || !f.has_guide;
    start_parts(&app, &s, id, import::Parts { channels, guide: f.has_guide, catalogue: false }, true)
}

#[tauri::command(async)]
fn pause_refresh(app: AppHandle, s: State<AppState>, id: i64) -> Res<()> {
    let t = s.transfer(id).ok_or("nothing is downloading for this playlist")?;
    t.pause();
    let _ = app.emit("sources-changed", id);
    Ok(())
}

#[tauri::command(async)]
fn resume_refresh(app: AppHandle, s: State<AppState>, id: i64) -> Res<()> {
    if let Some(t) = s.transfer(id) {
        t.resume();
    }
    let _ = app.emit("sources-changed", id);
    Ok(())
}

#[tauri::command(async)]
fn refresh_source(app: AppHandle, s: State<AppState>, id: i64, epg: bool) -> Res<()> {
    start_refresh(&app, &s, id, epg)
}

#[tauri::command(async)]
fn get_groups(s: State<AppState>) -> Res<catalog::Groups> {
    s.db.with(catalog::groups)
}

#[tauri::command(async)]
fn set_groups_hidden(s: State<AppState>, source_id: i64, ext_ids: Vec<String>, hidden: bool) -> Res<usize> {
    s.db.write(|c| catalog::set_groups_hidden(c, source_id, &ext_ids, hidden))
}

#[tauri::command(async)]
fn rename_group(s: State<AppState>, source_id: i64, ext_id: String, name: Option<String>) -> Res<()> {
    s.db.write(|c| catalog::rename_group(c, source_id, &ext_id, name.as_deref()))
}

#[tauri::command(async)]
fn set_group_order(s: State<AppState>, source_id: i64, ext_ids: Vec<String>) -> Res<()> {
    s.db.write(|c| catalog::set_group_order(c, source_id, &ext_ids))
}

#[tauri::command(async)]
fn set_channel_order(s: State<AppState>, source_id: i64, group_ext: String, ext_keys: Vec<String>) -> Res<()> {
    s.db.write(|c| catalog::set_channel_order(c, source_id, &group_ext, &ext_keys))
}

#[tauri::command(async)]
fn reset_channel_order(s: State<AppState>, source_id: i64, group_ext: String) -> Res<usize> {
    s.db.write(|c| catalog::reset_channel_order(c, source_id, &group_ext))
}

#[tauri::command(async)]
fn group_tree_channels(s: State<AppState>, group_id: i64) -> Res<Vec<catalog::TreeChannel>> {
    s.db.with(|c| catalog::tree_channels(c, group_id))
}

#[tauri::command(async)]
fn group_tree_search(s: State<AppState>, source_id: i64, query: String) -> Res<Vec<catalog::TreeChannel>> {
    s.db.with(|c| catalog::tree_search(c, source_id, &query, 400))
}

#[tauri::command(async)]
fn set_channels_hidden(s: State<AppState>, source_id: i64, group_ext: String, ext_keys: Vec<String>, hidden: bool) -> Res<()> {
    s.db.write(|c| catalog::set_channels_hidden(c, source_id, &group_ext, &ext_keys, hidden))
}

#[tauri::command(async)]
fn show_group_channels(s: State<AppState>, source_id: i64, group_ext: String) -> Res<usize> {
    s.db.write(|c| catalog::show_group_channels(c, source_id, &group_ext))
}

#[tauri::command(async)]
fn reset_groups(s: State<AppState>, source_id: i64) -> Res<usize> {
    s.db.write(|c| catalog::reset_groups(c, source_id))
}

#[tauri::command(async)]
fn get_channels(s: State<AppState>, group: GroupRef) -> Res<Vec<catalog::Channel>> {
    let t = now() + s.clock_offset;
    s.db.with(|c| catalog::channels(c, &group, t))
}

#[tauri::command(async)]
fn channel_by_key(s: State<AppState>, source_id: i64, key: String) -> Res<Option<catalog::Channel>> {
    s.db.with(|c| catalog::channel_by_key(c, source_id, &key))
}

#[tauri::command(async)]
fn channel_by_num(s: State<AppState>, num: i64) -> Res<Option<catalog::Channel>> {
    s.db.with(|c| catalog::channel_by_num(c, num))
}

#[tauri::command(async)]
fn get_epg(s: State<AppState>, keys: Vec<EpgKey>, from: i64, to: i64) -> Res<std::collections::HashMap<String, Vec<catalog::Prog>>> {
    s.db.with(|c| catalog::epg(c, &keys, from, to))
}

#[tauri::command(async)]
fn get_programme(s: State<AppState>, id: i64) -> Res<Option<catalog::ProgDetail>> {
    s.db.with(|c| catalog::programme(c, id))
}

#[tauri::command(async)]
fn epg_range(s: State<AppState>) -> Res<catalog::EpgRange> {
    s.db.with(catalog::epg_range)
}

#[tauri::command(async)]
fn search(s: State<AppState>, q: String, cc: String, now: i64) -> Res<search::Results> {
    let country = s.db.setting("preferred_country").unwrap_or_else(|| "FR".into());
    s.db.with(|c| search::search(c, &q, &cc, now, &search::Prefs { country: &country }))
}

#[tauri::command(async)]
fn toggle_favourite(s: State<AppState>, source_id: i64, key: String) -> Res<bool> {
    s.db.write(|c| catalog::toggle_favourite(c, source_id, &key))
}

#[tauri::command(async)]
fn list_reminders(s: State<AppState>, now: i64) -> Res<Vec<Reminder>> {
    s.db.with(|c| catalog::reminders(c, now))
}

#[tauri::command(async)]
fn schedule_recording(s: State<AppState>, channel_id: i64, title: String, start: i64, stop: i64) -> Res<i64> {
    s.db.write(|c| Ok(recording::schedule(c, channel_id, &title, start, stop)))?
}

#[tauri::command(async)]
fn list_recordings(s: State<AppState>) -> Res<Vec<recording::Rec>> {
    Ok(recording::with_sizes(s.db.with(recording::list)?))
}

#[tauri::command(async)]
fn record_now(app: AppHandle, s: State<AppState>, title: String, start: i64, stop: i64) -> Res<i64> {
    recording::record_now(&app, &s, &title, start, stop)
}

#[tauri::command(async)]
fn stop_recording(app: AppHandle, s: State<AppState>) -> Res<()> {
    recording::stop_active(&app, &s)
}

#[tauri::command(async)]
fn play_recording(app: AppHandle, s: State<AppState>, id: i64, request: u64) -> Res<()> {
    let path = recording::file_of(&app, &s, id)?;
    recording::release_for_playback(&app, &s)?;
    s.player()?.load_local(std::path::Path::new(&path), Some(request))
}

#[tauri::command(async)]
fn show_recording_in_folder(s: State<AppState>, id: i64) -> Res<()> {
    let path = recording::shown_file_of(&s, id)?;
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(format!("/select,{}", path.replace('/', "\\")));
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(&path);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn pause_recording(app: AppHandle, s: State<AppState>) -> Res<()> {
    recording::pause_active(&app, &s)
}

#[tauri::command(async)]
fn resume_recording(app: AppHandle, s: State<AppState>) -> Res<()> {
    recording::resume_active(&app, &s)
}

#[tauri::command(async)]
fn recording_state(s: State<AppState>) -> recording::RecState {
    recording::state(&s)
}

#[tauri::command(async)]
fn cancel_recording(app: AppHandle, s: State<AppState>, id: i64) -> Res<()> {
    recording::cancel(&app, &s, id)
}

#[tauri::command(async)]
fn delete_recording(app: AppHandle, s: State<AppState>, id: i64, remove_file: bool) -> Res<()> {
    recording::delete(&app, &s, id, remove_file)
}

#[tauri::command(async)]
fn clear_reminders(s: State<AppState>, source_id: Option<i64>, key: Option<String>) -> Res<usize> {
    let ch = source_id.zip(key);
    s.db.write(|c| catalog::clear_reminders(c, ch.as_ref().map(|(id, k)| (*id, k.as_str()))))
}

#[tauri::command(async)]
fn toggle_reminder(s: State<AppState>, reminder: Reminder) -> Res<bool> {
    s.db.write(|c| catalog::toggle_reminder(c, &reminder))
}

#[tauri::command(async)]
fn get_setting(s: State<AppState>, key: String) -> Res<Option<String>> {
    Ok(s.db.setting(&key))
}

#[tauri::command(async)]
fn set_setting(s: State<AppState>, key: String, value: String) -> Res<()> {
    const KEYS: [&str; 13] = [
        "last_channel", "search_countries", "muted", "volume", "preferred_country", "audio_order",
        "close_to_tray", "live_format", "read_ahead_mib", "vod_cat_movie", "vod_cat_series", recording::DIR_KEY,
        auto_refresh::SETTING,
    ];
    if !KEYS.contains(&key.as_str()) {
        return Err(format!("unknown setting: {key}"));
    }
    if key == recording::DIR_KEY && !value.is_empty() {
        let p = std::path::Path::new(&value);
        if !p.is_absolute() || !p.is_dir() {
            return Err("the recordings folder must be an existing folder".into());
        }
    }
    s.db.set_setting(&key, &value)
}

pub(crate) fn source_addr(s: &AppState, source_id: i64) -> Res<import::SourceRow> {
    let c = s.db.conn.lock().map_err(|_| "db lock poisoned")?;
    import::load_source(&c, source_id)
}

pub(crate) fn audio_languages(order: &str) -> &'static str {
    match order {
        "original" => "vo,vost,original,eng,en,english,fre,fra,fr",
        "english" => "eng,en,english,fre,fra,fr,vo,vost,original",
        _ => "fre,fra,fr,eng,en,english,vo,vost,original",
    }
}

pub(crate) fn set_stream_source(s: &AppState, source_id: i64) {
    if let Ok(mut g) = s.stream_source.lock() {
        if g[0] != Some(source_id) {
            g[1] = g[0];
            g[0] = Some(source_id);
        }
    }
}

#[tauri::command(async)]
fn current_connections(s: State<AppState>, fresh: bool) -> Res<Option<account::Connections>> {
    let current = s.stream_source.lock().map(|g| g[0]).unwrap_or(None);
    let ids: Vec<i64> = s.db.with(|c| {
        let mut st = c.prepare("SELECT id FROM sources WHERE kind='xtream' ORDER BY id")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    })?;
    match current.filter(|id| ids.contains(id)).or(ids.first().copied()) {
        Some(id) => account::check(&s, id, fresh),
        None => Ok(None),
    }
}

#[tauri::command(async)]
fn account_connections(s: State<AppState>, source_id: i64, fresh: bool) -> Res<Option<account::Connections>> {
    account::check(&s, source_id, fresh)
}

#[tauri::command(async)]
fn explain_stream_failure(s: State<AppState>, source_id: i64) -> Option<String> {
    account::explain_failure(&s, source_id)
}

pub(crate) fn apply_audio_order(s: &AppState) {
    apply_tracks(s, None);
}

fn apply_tracks(s: &AppState, pref: Option<&tracks::TrackPref>) {
    let order = s.db.setting("audio_order").unwrap_or_else(|| "french".into());
    if let Ok(p) = s.player() {
        let _ = p.set("aid", "auto");
        let _ = p.set("sid", if tracks::subs_off(pref) { "no" } else { "auto" });
        let _ = p.set("alang", &tracks::alang(pref, audio_languages(&order)));
        let _ = p.set("slang", &tracks::slang(pref));
    }
}

#[tauri::command(async)]
fn get_track_pref(s: State<AppState>, source_id: i64, key: tracks::TrackKey) -> Res<Option<tracks::TrackPref>> {
    s.db.with(|c| Ok(tracks::get(c, source_id, &key)))?
}

#[tauri::command(async)]
fn save_track_pref(s: State<AppState>, source_id: i64, key: tracks::TrackKey, which: String, lang: Option<String>, hint: Option<String>) -> Res<()> {
    s.db.write(|c| Ok(tracks::save(c, source_id, &key, &which, lang.as_deref(), hint.as_deref())))?
}

#[tauri::command(async)]
fn count_track_prefs(s: State<AppState>) -> Res<i64> {
    s.db.with(tracks::count)
}

#[tauri::command(async)]
fn reset_track_prefs(s: State<AppState>) -> Res<usize> {
    s.db.write(tracks::reset)
}

pub(crate) fn channel_address(s: &AppState, src: &import::SourceRow, id: i64, show: Option<(i64, i64)>, format: &str) -> Res<String> {
    let row = |r: &rusqlite::Row| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?));
    let (url, stream, template, correction) =
        s.db.with(|c| c.query_row("SELECT url, stream_id, catchup_url, catchup_correction FROM channels WHERE id=?", [id], row))?;
    let xtream = stream.filter(|_| src.kind == "xtream");
    let address = match (xtream, show) {
        (Some(sid), None) => urls::xtream_live(&src.addr, sid, format),
        (Some(sid), Some((start, stop))) => urls::xtream_catchup(&src.addr, sid, start, stop),
        (None, None) => url.ok_or("channel has no stream URL")?,
        (None, Some((start, stop))) => {
            let template = template.ok_or("catchup is not available on this channel")?;
            catchup::address(&template, correction, &catchup::Show { start, stop, now: now() }, &chrono::Local)?
        }
    };
    s.playable(address)
}

pub(crate) fn show_end(src: &import::SourceRow, start: i64, stop: i64) -> Option<f64> {
    (src.kind != "xtream").then_some((stop - start) as f64)
}

#[tauri::command(async)]
fn play_channel(app: AppHandle, s: State<AppState>, id: i64, request: u64) -> Res<()> {
    recording::release_for_playback(&app, &s)?;
    apply_audio_order(&s);
    let ch = s.db.with(|c| catalog::channel(c, id))?.ok_or("channel not found")?;
    let src = source_addr(&s, ch.source_id)?;
    let fmt = s.db.setting("live_format").unwrap_or_else(|| "ts".into());
    let url = channel_address(&s, &src, id, None, &fmt)?;
    let gen = s.player()?.load_live(&url, Some(request))?;
    recording::set_playing(&s, recording::Playing { gen, source_id: ch.source_id, key: ch.key.clone(), catchup: false });
    set_stream_source(&s, ch.source_id);
    s.db.write(|c| catalog::touch_recent(c, ch.source_id, &ch.key))
}

#[tauri::command(async)]
fn play_catchup(app: AppHandle, s: State<AppState>, id: i64, start: i64, stop: i64, offset: Option<f64>, request: u64) -> Res<()> {
    recording::release_for_playback(&app, &s)?;
    apply_audio_order(&s);
    let ch = s.db.with(|c| catalog::channel(c, id))?.ok_or("channel not found")?;
    if ch.archive_days <= 0 {
        return Err("catchup is not available on this channel".into());
    }
    let src = source_addr(&s, ch.source_id)?;
    let url = channel_address(&s, &src, id, Some((start, stop)), "ts")?;
    let gen = s.player()?.load(&url, offset, show_end(&src, start, stop), Some(request))?;
    recording::set_playing(&s, recording::Playing { gen, source_id: ch.source_id, key: ch.key.clone(), catchup: true });
    set_stream_source(&s, ch.source_id);
    Ok(())
}

#[tauri::command(async)]
fn vod_categories(s: State<AppState>, kind: String) -> Res<Vec<vod::Category>> {
    let k = vod::Kind::parse(&kind)?;
    let have = s.db.with(|c| vod::categories(c, k))?;
    if !have.is_empty() {
        return Ok(have);
    }
    let _g = s.vod_fetch.lock().map_err(|_| "lock")?;
    let ids: Vec<i64> = s.db.with(|c| {
        let mut st = c.prepare("SELECT id FROM sources WHERE kind='xtream' ORDER BY id")?;
        let v = st.query_map([], |r| r.get(0))?.collect();
        v
    })?;
    for id in ids {
        if !s.db.with(|c| vod::categories(c, k))?.iter().any(|x| x.source_id == id) {
            let src = source_addr(&s, id)?;
            let cats = s.fetcher().and_then(|f| vod::fetch_categories(f.as_ref(), &src.addr, k)).map_err(|e| split_offline(e).0)?;
            s.db.write(|c| vod::write_categories(c, id, k, &cats))?;
        }
    }
    s.db.with(|c| vod::categories(c, k))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VodItems {
    items: Vec<vod::Item>,
    fetched: Option<i64>,
    error: Option<String>,
    offline: bool,
    stale: bool,
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn split_offline(e: String) -> (String, bool) {
    match e.strip_prefix(import::fetch::OFFLINE) {
        Some(rest) => (rest.to_string(), true),
        None => (e, false),
    }
}

#[tauri::command(async)]
fn vod_items(s: State<AppState>, source_id: i64, kind: String, cat: i64, sort: String, refresh: bool) -> Res<VodItems> {
    let k = vod::Kind::parse(&kind)?;
    let before = s.db.with(|c| vod::category_fetched(c, source_id, k, cat))?;
    let mut error = None;
    let mut offline = false;
    if refresh || before.is_none() {
        let me = (source_id, k.as_str(), cat);
        if let Ok(mut w) = s.vod_want.lock() {
            *w = Some(me);
        }
        let _g = s.vod_fetch.lock().map_err(|_| "lock")?;
        let still_wanted = s.vod_want.lock().map(|w| *w == Some(me)).unwrap_or(true);
        if still_wanted && s.db.with(|c| vod::category_fetched(c, source_id, k, cat))? == before {
            let src = source_addr(&s, source_id)?;
            match s.fetcher().and_then(|f| vod::fetch_items(f.as_ref(), &src.addr, k, cat)) {
                Ok(items) => {
                    let mut c = db::open(&s.db.path).map_err(|e| e.to_string())?;
                    vod::write_items(&mut c, source_id, k, cat, &items).map_err(|e| e.to_string())?;
                }
                Err(e) => (error, offline) = { let (m, o) = split_offline(e); (Some(m), o) },
            }
        }
    }
    let fetched = s.db.with(|c| vod::category_fetched(c, source_id, k, cat))?;
    let items = s.db.with(|c| vod::items(c, source_id, k, cat, &sort))?;
    let stale = fetched.is_some_and(|t| now() - t > vod::ITEMS_TTL);
    Ok(VodItems { items, fetched, error, offline, stale })
}

fn info_json(s: &AppState, source_id: i64, k: vod::Kind, id: i64, refresh: bool) -> Res<serde_json::Value> {
    let cached = s.db.with(|c| vod::cached_info(c, source_id, k, id))?;
    let fresh = |x: &Option<(i64, String)>| !refresh && x.as_ref().is_some_and(|(t, _)| now() - t <= vod::INFO_TTL);
    if fresh(&cached) {
        return serde_json::from_str(&cached.unwrap_or_default().1).map_err(|e| e.to_string());
    }
    let _g = s.vod_fetch.lock().map_err(|_| "lock")?;
    let src = source_addr(s, source_id)?;
    match s.fetcher().and_then(|f| vod::fetch_info(f.as_ref(), &src.addr, k, id)) {
        Ok(v) => {
            s.db.write(|c| vod::store_info(c, source_id, k, id, &v))?;
            Ok(v)
        }
        Err(e) => match cached {
            Some((_, j)) => serde_json::from_str(&j).map_err(|e| e.to_string()),
            None => Err(e),
        },
    }
}

#[tauri::command(async)]
fn movie_info(s: State<AppState>, source_id: i64, id: i64, refresh: bool) -> Res<vod::MovieDetail> {
    let mut d = match info_json(&s, source_id, vod::Kind::Movie, id, refresh) {
        Ok(v) => vod::movie_detail(source_id, id, &v),
        Err(e) => {
            let (msg, offline) = split_offline(e.clone());
            let note = if offline { "Full details are not in the offline data".to_string() } else { format!("Details unavailable: {msg}") };
            s.db.with(|c| vod::movie_from_list(c, source_id, id, note))?.ok_or(e)?
        }
    };
    s.db.with(|c| vod::attach_movie_resume(c, &mut d))?;
    Ok(d)
}

#[tauri::command(async)]
fn series_info(s: State<AppState>, source_id: i64, id: i64, refresh: bool) -> Res<vod::SeriesDetail> {
    let v = info_json(&s, source_id, vod::Kind::Series, id, refresh)?;
    let mut d = vod::series_detail(source_id, id, &v);
    s.db.with(|c| vod::attach_episode_resume(c, &mut d))?;
    Ok(d)
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
fn play_vod(app: AppHandle, s: State<AppState>, source_id: i64, kind: String, id: i64, ext: String, start: Option<f64>, tracks: Option<tracks::TrackKey>, request: u64) -> Res<()> {
    recording::release_for_playback(&app, &s)?;
    let pref = match &tracks {
        Some(k) => s.db.with(|c| Ok(tracks::get(c, source_id, k)))?.unwrap_or(None),
        None => None,
    };
    apply_tracks(&s, pref.as_ref());
    let src = source_addr(&s, source_id)?;
    if src.kind != "xtream" {
        return Err("movies and series need an Xtream Codes source".into());
    }
    let url = match kind.as_str() {
        "movie" => urls::xtream_movie(&src.addr, id, &ext),
        "episode" => urls::xtream_episode(&src.addr, id, &ext),
        k => return Err(format!("unknown kind {k}")),
    };
    let url = s.playable_as(url, true)?;
    set_stream_source(&s, source_id);
    s.player()?.load(&url, start.filter(|t| *t > 1.0), None, Some(request)).map(|_| ())
}

#[tauri::command(async)]
fn save_progress(s: State<AppState>, p: vod::ProgressIn) -> Res<()> {
    s.db.write(|c| vod::save_progress(c, &p))
}

#[tauri::command(async)]
fn set_watched(s: State<AppState>, source_id: i64, kind: String, id: i64, watched: bool) -> Res<()> {
    s.db.write(|c| vod::set_watched(c, source_id, &kind, id, watched))
}

#[tauri::command(async)]
fn continue_watching(s: State<AppState>, kind: String) -> Res<Vec<vod::Continue>> {
    let kinds: &[&str] = if kind == "series" { &["episode"] } else { &["movie"] };
    s.db.with(|c| vod::continue_watching(c, kinds, 24))
}

#[tauri::command(async)]
fn search_vod(s: State<AppState>, q: String) -> Res<Vec<vod::Item>> {
    s.db.with(|c| vod::search(c, &q, 40))
}

#[tauri::command(async)]
fn player_stop(app: AppHandle, s: State<AppState>) -> Res<()> {
    let released = recording::release_for_playback(&app, &s);
    s.player()?.stop()?;
    released
}

#[tauri::command(async)]
fn player_command(s: State<AppState>, args: Vec<String>) -> Res<()> {
    let a = guard::player_command(&args)?;
    s.player()?.command(&a)
}

#[tauri::command(async)]
fn player_set(s: State<AppState>, name: String, value: String) -> Res<()> {
    guard::player_property(&name, &value)?;
    s.player()?.set(&name, &value)
}

#[tauri::command(async)]
fn player_get(s: State<AppState>, name: String) -> Res<Option<String>> {
    guard::player_readable(&name)?;
    Ok(s.player()?.get(&name))
}

#[tauri::command(async)]
fn video_rect(s: State<AppState>, x: f64, y: f64, w: f64, h: f64, cw: f64, ch: f64) -> Res<()> {
    s.player()?.video_rect(x, y, w, h, cw, ch)
}

#[tauri::command]
fn set_tray_recording(app: AppHandle, on: bool) -> Res<()> {
    let Some(tray) = app.tray_by_id("main") else { return Ok(()) };
    let tip = if on { "AlterTV · Recording" } else { "AlterTV" };
    tray.set_tooltip(Some(tip)).map_err(|e| e.to_string())?;
    let icon = if on {
        Some(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-recording.png")).map_err(|e| e.to_string())?)
    } else if cfg!(target_os = "macos") {
        Some(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png")).map_err(|e| e.to_string())?)
    } else {
        app.default_window_icon().cloned()
    };
    #[cfg(target_os = "macos")]
    if !on {
        return tray.set_icon_templated(icon).map_err(|e| e.to_string());
    }
    tray.set_icon(icon).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_pip(s: State<AppState>, on: bool) -> Res<bool> {
    s.player()?.set_pip(on)?;
    Ok(on)
}

#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, on: bool) -> Res<()> {
    window_fullscreen(&window, on).map_err(|e| e.to_string())
}

fn window_fullscreen(window: &tauri::WebviewWindow, on: bool) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    {
        window.set_simple_fullscreen(on)?;
        return window.set_focus();
    }
    #[cfg(not(target_os = "macos"))]
    window.set_fullscreen(on)
}

pub(crate) fn show_main(app: &AppHandle) {
    if let Some(p) = app.try_state::<AppState>().and_then(|s| s.player.get().cloned()) {
        if p.pip_active() {
            if let Err(e) = p.set_pip(false) {
                eprintln!("[player] leaving picture in picture: {e}");
            }
            let _ = app.emit("pip-changed", p.pip_active());
        }
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = app.emit("app-shown", ());
}

pub(crate) fn shutdown_player(p: Arc<Player>) {
    #[cfg(target_os = "macos")]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            static kCFRunLoopDefaultMode: *const std::ffi::c_void;
            fn CFRunLoopRunInMode(mode: *const std::ffi::c_void, seconds: f64, return_after_source_handled: u8) -> i32;
        }
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        std::thread::spawn(move || {
            p.shutdown();
            flag.store(true, Ordering::SeqCst);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while !done.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.02, 1) };
        }
    }
    #[cfg(not(target_os = "macos"))]
    p.shutdown();
}

pub(crate) fn hide_to_tray(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = window_fullscreen(&w, false);
        let _ = w.hide();
    }
    let Some(shown) = app.try_state::<AppState>().and_then(|s| s.player().ok().map(|p| p.current())) else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let s = app.state::<AppState>();
        let _starting = s.scheduled_start.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(player) = s.player() else { return };
        let recording_now = s.active_rec.lock().unwrap_or_else(|p| p.into_inner()).is_some();
        let kept = recording_now || player.current() != shown;
        let _ = app.emit("app-hidden", kept);
        if !kept {
            if let Err(e) = player.stop_if_current(shown) {
                eprintln!("[player] the stream could not be stopped when hiding: {e}");
            }
        }
    });
}

fn bootstrap_dev_source(db: &Db, dir: &std::path::Path) -> Res<()> {
    let n: i64 = db.with(|c| c.query_row("SELECT count(*) FROM sources", [], |r| r.get(0)))?;
    if n > 0 {
        return Ok(());
    }
    let auth: serde_json::Value = serde_json::from_reader(std::fs::File::open(dir.join("auth.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let si = &auth["server_info"];
    let ui = &auth["user_info"];
    let url = format!(
        "{}://{}:{}",
        si["server_protocol"].as_str().unwrap_or("http"),
        si["url"].as_str().unwrap_or(""),
        si["port"].as_str().unwrap_or("80")
    );
    db.write(|c| {
        c.execute(
            "INSERT INTO sources(kind, name, url, username, password) VALUES('xtream', 'Max IPTV (cached)', ?, ?, ?)",
            params![url, ui["username"].as_str(), ui["password"].as_str()],
        )
    })?;
    Ok(())
}

pub fn run() {
    let dev = DevConfig::from_env();
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(images::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || responder.respond(images::serve(&app, request.uri(), USER_AGENT)));
        })
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri::plugin::Builder::<tauri::Wry>::new("navigation-guard").on_navigation(|_, url| guard::app_page(url)).build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Pending::default())
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            #[cfg(target_os = "macos")]
            if let WindowEvent::Resized(_) = event {
                if let Some(p) = window.app_handle().try_state::<AppState>().and_then(|s| s.player.get().cloned()) {
                    p.follow_parent();
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let to_tray = app
                    .try_state::<AppState>()
                    .map(|s| !matches!(s.db.setting("close_to_tray").as_deref(), Some("0") | Some("quit")))
                    .unwrap_or(true);
                if to_tray {
                    api.prevent_close();
                    hide_to_tray(app);
                }
            }
        })
        .setup(move |app| {
            let h = app.handle().clone();
            std::thread::spawn(move || images::prune(&h));
            let db_path = std::env::var("IPTV_DB")
                .map(PathBuf::from)
                .unwrap_or(app.path().app_data_dir()?.join("iptv.db"));
            let db = Arc::new(Db::init(&db_path)?);
            remember_secrets(&db);
            db.write(|c| c.execute("UPDATE sources SET info=json_remove(info, '$.username', '$.password') WHERE json_valid(info) AND (json_extract(info, '$.password') IS NOT NULL OR json_extract(info, '$.username') IS NOT NULL)", []))?;
            println!("[app] database {}", db_path.display());
            let guide: Option<(i64, i64)> = db
                .with(|c| c.query_row("SELECT min(p.start), max(p.stop) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen", [], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))))
                .ok()
                .and_then(|(a, b)| a.zip(b));
            let offset = if dev.data_dir.is_some() { clock_offset(dev.clock.as_deref(), now(), guide) } else { 0 };
            if offset != 0 {
                println!("[app] dev clock shifted by {offset} s");
            }
            db.write(|c| c.execute("DELETE FROM reminders WHERE stop <= ?", [now() + offset]))?;
            if let Some(d) = &dev.data_dir {
                bootstrap_dev_source(&db, d)?;
                println!("[app] dev data: {}", d.display());
            }
            if !dev.allow_network {
                println!("[app] network disabled (dev build)");
            }
            let state = AppState {
                db,
                player: OnceLock::new(),
                dev,
                importing: Mutex::new(HashSet::new()),
                transfers: Mutex::new(HashMap::new()),
                http: OnceLock::new(),
                vod_fetch: Mutex::new(()),
                vod_want: Mutex::new(None),
                stream_source: Mutex::new([None, None]),
                clock_offset: offset,
                active_rec: Mutex::new(None),
                scheduled_start: Mutex::new(()),
                now_playing: Mutex::new(None),
            };
            let win = app.get_webview_window("main").ok_or("main window missing")?;
            #[cfg(windows)]
            let parent = win.hwnd()?.0 as isize;
            #[cfg(target_os = "macos")]
            let parent = win.ns_view()? as isize;
            #[cfg(windows)]
            let dll = std::env::current_exe()?.with_file_name("libmpv-2.dll");
            #[cfg(target_os = "macos")]
            let dll = std::env::current_exe()?.with_file_name("../Resources/libmpv.2.dylib");
            #[cfg(target_os = "macos")]
            if std::env::var_os("VK_DRIVER_FILES").is_none() && std::env::var_os("VK_ICD_FILENAMES").is_none() {
                std::env::set_var("VK_DRIVER_FILES", dll.with_file_name("MoltenVK_icd.json"));
            }
            #[cfg(target_os = "macos")]
            std::env::set_var("MPVBUNDLE", "true");
            let read_ahead = state.db.setting("read_ahead_mib").and_then(|v| v.parse().ok()).unwrap_or(32);
            match Player::start(app.handle(), parent, &dll, &PlayerConfig { user_agent: USER_AGENT.into(), read_ahead_mib: read_ahead }) {
                Ok(p) => {
                    let _ = state.player.set(p);
                }
                Err(e) => {
                    eprintln!("[app] player unavailable: {e}");
                    let _ = PLAYER_ERROR.set(e);
                }
            }
            app.manage(state);
            purge_guides(app.handle(), None);
            recording::recover(app.handle());
            recording::spawn(app.handle().clone());
            vod_sync::spawn(app.handle().clone());
            auto_refresh::spawn(app.handle().clone());
            let show = MenuItem::with_id(app, "show", "Show AlterTV", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit AlterTV", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("AlterTV")
                .menu(&menu)
                .show_menu_on_right_click(true)
                .on_menu_event(|app, e| match e.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                        show_main(tray.app_handle());
                    }
                });
            #[cfg(target_os = "macos")]
            {
                let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
                tray = tray.icon_templated(icon);
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info, list_sources, add_source, get_source_for_edit, update_source, delete_source, refresh_source, update_now, pause_refresh, resume_refresh,
            schedule_recording, list_recordings, cancel_recording, delete_recording, record_now, stop_recording, pause_recording, resume_recording, recording_state, play_recording, show_recording_in_folder,
            get_groups, set_groups_hidden, channel_by_key, rename_group, set_group_order, reset_groups, set_channel_order, reset_channel_order, group_tree_channels, group_tree_search, set_channels_hidden, show_group_channels, get_channels, channel_by_num, get_epg, get_programme, epg_range, search,
            toggle_favourite, list_reminders, toggle_reminder, clear_reminders, get_setting, set_setting,
            play_channel, play_catchup, player_stop,
            vod_categories, vod_items, movie_info, series_info, play_vod, save_progress, set_watched,
            continue_watching, search_vod, player_command, player_set, player_get,
            video_rect, set_fullscreen, set_pip, set_tray_recording, updates::check_update, updates::install_update,
            get_track_pref, save_track_pref, count_track_prefs, reset_track_prefs, account_connections, current_connections, explain_stream_failure
        ])
        .build(tauri::generate_context!())
        .expect("failed to build app")
        .run(|app, ev| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = ev {
                show_main(app);
            }
            if let tauri::RunEvent::Exit = ev {
                if let Some(s) = app.try_state::<AppState>() {
                    if let Some(p) = s.player.get() {
                        shutdown_player(p.clone());
                    }
                }
            }
        });
}
