mod catalog;
mod db;
mod import;
mod names;
mod player;
mod search;
mod urls;
#[cfg(test)]
mod cached_import_test;

use catalog::{EpgKey, GroupRef, Reminder};
use db::Db;
use import::fetch::{Fetch, FileFetch, HttpFetch};
use player::{Player, PlayerConfig};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, State};

const USER_AGENT: &str = "TiviMate/4.7.0";

struct DevConfig {
    data_dir: Option<PathBuf>,
    stream_override: Option<String>,
    allow_network: bool,
}

impl DevConfig {
    fn from_env() -> Self {
        let p = |k: &str| std::env::var(k).ok().filter(|s| !s.is_empty());
        DevConfig {
            data_dir: p("IPTV_DEV_DATA").map(PathBuf::from),
            stream_override: p("IPTV_DEV_STREAM"),
            allow_network: !cfg!(debug_assertions) || p("IPTV_ALLOW_NETWORK").as_deref() == Some("1"),
        }
    }
}

struct AppState {
    db: Arc<Db>,
    player: OnceLock<Arc<Player>>,
    dev: DevConfig,
    importing: Mutex<HashSet<i64>>,
}

impl AppState {
    fn fetcher(&self) -> Result<Box<dyn Fetch>, String> {
        if let Some(d) = &self.dev.data_dir {
            return Ok(Box::new(FileFetch { dir: d.clone() }));
        }
        if !self.dev.allow_network {
            return Err("network access is disabled in dev builds (set IPTV_DEV_DATA, or IPTV_ALLOW_NETWORK=1)".into());
        }
        Ok(Box::new(HttpFetch::new(USER_AGENT)))
    }

    fn playable(&self, url: String) -> Result<String, String> {
        if let Some(o) = &self.dev.stream_override {
            return Ok(o.clone());
        }
        if !self.dev.allow_network {
            return Err("provider streams are disabled in dev builds (set IPTV_DEV_STREAM, or IPTV_ALLOW_NETWORK=1)".into());
        }
        Ok(url)
    }

    fn player(&self) -> Result<&Arc<Player>, String> {
        self.player.get().ok_or_else(|| "player not ready".into())
    }
}

type Res<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    dev_data: Option<String>,
    stream_override: Option<String>,
    allow_network: bool,
    player_ready: bool,
    player_error: Option<String>,
}

static PLAYER_ERROR: OnceLock<String> = OnceLock::new();

#[tauri::command]
fn app_info(s: State<AppState>) -> AppInfo {
    AppInfo {
        dev_data: s.dev.data_dir.as_ref().map(|d| d.display().to_string()),
        stream_override: s.dev.stream_override.clone(),
        allow_network: s.dev.allow_network,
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
    info: Option<serde_json::Value>,
    groups: i64,
    channels: i64,
    programmes: i64,
    catchup: i64,
    importing: bool,
}

fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split(['/', '?']).next().unwrap_or("").to_string()
}

#[tauri::command(async)]
fn list_sources(s: State<AppState>) -> Res<Vec<SourceInfo>> {
    let busy = s.importing.lock().map(|g| g.clone()).unwrap_or_default();
    s.db.with(|c| {
        let mut st = c.prepare(
            "SELECT id, kind, name, url, last_refresh, last_epg, info,
               (SELECT count(*) FROM groups g WHERE g.source_id=s.id),
               (SELECT count(*) FROM channels c WHERE c.source_id=s.id),
               (SELECT count(*) FROM programmes p WHERE p.source_id=s.id),
               (SELECT count(*) FROM channels c WHERE c.source_id=s.id AND c.archive_days>0)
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
                })
            })?
            .collect();
        v
    })
}

#[derive(Deserialize)]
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
    let id = s.db.with(|c| {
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
fn delete_source(s: State<AppState>, id: i64) -> Res<()> {
    s.db.with(|c| {
        c.execute_batch("BEGIN")?;
        for t in ["programmes", "channels", "groups", "favourites", "recent", "reminders"] {
            c.execute(&format!("DELETE FROM {t} WHERE source_id=?"), [id])?;
        }
        c.execute("DELETE FROM sources WHERE id=?", [id])?;
        for f in ["channels_fts", "groups_fts", "prog_fts"] {
            c.execute(&format!("INSERT INTO {f}({f}) VALUES('rebuild')"), [])?;
        }
        c.execute_batch("COMMIT")
    })
}

fn start_refresh(app: &AppHandle, s: &AppState, id: i64, with_epg: bool) -> Res<()> {
    {
        let mut g = s.importing.lock().map_err(|_| "lock")?;
        if !g.insert(id) {
            return Err("this source is already refreshing".into());
        }
    }
    let fetch = match s.fetcher() {
        Ok(f) => f,
        Err(e) => {
            s.importing.lock().map_err(|_| "lock")?.remove(&id);
            return Err(e);
        }
    };
    let path = s.db.path.clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let emit = |p: import::Progress| {
            let _ = app.emit("import-progress", p);
        };
        let r = import::refresh(&path, id, with_epg, fetch.as_ref(), &emit);
        if let Some(st) = app.try_state::<AppState>() {
            if let Ok(mut g) = st.importing.lock() {
                g.remove(&id);
            }
        }
        let payload = match r {
            Ok(sum) => serde_json::json!({ "sourceId": id, "ok": true, "summary": sum }),
            Err(e) => serde_json::json!({ "sourceId": id, "ok": false, "error": e }),
        };
        let _ = app.emit("import-done", payload);
    });
    Ok(())
}

#[tauri::command(async)]
fn refresh_source(app: AppHandle, s: State<AppState>, id: i64, epg: bool) -> Res<()> {
    start_refresh(&app, &s, id, epg)
}

#[tauri::command(async)]
fn get_groups(s: State<AppState>, now: i64) -> Res<catalog::Groups> {
    s.db.with(|c| catalog::groups(c, now))
}

#[tauri::command(async)]
fn get_channels(s: State<AppState>, group: GroupRef) -> Res<Vec<catalog::Channel>> {
    s.db.with(|c| catalog::channels(c, &group))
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
    s.db.with(|c| catalog::toggle_favourite(c, source_id, &key))
}

#[tauri::command(async)]
fn list_reminders(s: State<AppState>, now: i64) -> Res<Vec<Reminder>> {
    s.db.with(|c| catalog::reminders(c, now))
}

#[tauri::command(async)]
fn clear_reminders(s: State<AppState>, source_id: Option<i64>, key: Option<String>) -> Res<usize> {
    let ch = source_id.zip(key);
    s.db.with(|c| catalog::clear_reminders(c, ch.as_ref().map(|(id, k)| (*id, k.as_str()))))
}

#[tauri::command(async)]
fn toggle_reminder(s: State<AppState>, reminder: Reminder) -> Res<bool> {
    s.db.with(|c| catalog::toggle_reminder(c, &reminder))
}

#[tauri::command(async)]
fn get_setting(s: State<AppState>, key: String) -> Res<Option<String>> {
    Ok(s.db.setting(&key))
}

#[tauri::command(async)]
fn set_setting(s: State<AppState>, key: String, value: String) -> Res<()> {
    s.db.set_setting(&key, &value)
}

fn source_addr(s: &AppState, source_id: i64) -> Res<import::SourceRow> {
    let c = s.db.conn.lock().map_err(|_| "db lock poisoned")?;
    import::load_source(&c, source_id)
}

#[tauri::command(async)]
fn play_channel(s: State<AppState>, id: i64) -> Res<()> {
    let ch = s.db.with(|c| catalog::channel(c, id))?.ok_or("channel not found")?;
    let src = source_addr(&s, ch.source_id)?;
    let fmt = s.db.setting("live_format").unwrap_or_else(|| "ts".into());
    let url = s.db.with(|c| c.query_row("SELECT url, stream_id FROM channels WHERE id=?", [id], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?))))?;
    let url = match (src.kind.as_str(), url) {
        ("xtream", (_, Some(sid))) => urls::xtream_live(&src.addr, sid, &fmt),
        (_, (Some(u), _)) => u,
        _ => return Err("channel has no stream URL".into()),
    };
    let url = s.playable(url)?;
    s.player()?.load(&url, None)?;
    s.db.with(|c| catalog::touch_recent(c, ch.source_id, &ch.key))
}

#[tauri::command(async)]
fn play_catchup(s: State<AppState>, id: i64, start: i64, stop: i64, offset: Option<f64>) -> Res<()> {
    let ch = s.db.with(|c| catalog::channel(c, id))?.ok_or("channel not found")?;
    if ch.archive_days <= 0 {
        return Err("catchup is not available on this channel".into());
    }
    let src = source_addr(&s, ch.source_id)?;
    let sid: Option<i64> = s.db.with(|c| c.query_row("SELECT stream_id FROM channels WHERE id=?", [id], |r| r.get(0)))?;
    let url = match (src.kind.as_str(), sid) {
        ("xtream", Some(sid)) => urls::xtream_catchup(&src.addr, sid, start, stop),
        _ => return Err("catchup for M3U playlists is not supported yet".into()),
    };
    let url = s.playable(url)?;
    s.player()?.load(&url, offset)
}

#[tauri::command(async)]
fn player_stop(s: State<AppState>) -> Res<()> {
    s.player()?.stop()
}

#[tauri::command(async)]
fn player_command(s: State<AppState>, args: Vec<String>) -> Res<()> {
    let a: Vec<&str> = args.iter().map(|x| x.as_str()).collect();
    if a.first() == Some(&"loadfile") {
        return Err("use play_channel / play_catchup".into());
    }
    s.player()?.command(&a)
}

#[tauri::command(async)]
fn player_set(s: State<AppState>, name: String, value: String) -> Res<()> {
    s.player()?.set(&name, &value)
}

#[tauri::command(async)]
fn player_get(s: State<AppState>, name: String) -> Res<Option<String>> {
    Ok(s.player()?.get(&name))
}

#[tauri::command(async)]
fn video_rect(s: State<AppState>, x: f64, y: f64, w: f64, h: f64, cw: f64, ch: f64) -> Res<()> {
    s.player()?.video_rect(x, y, w, h, cw, ch)
}

#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, on: bool) -> Res<()> {
    window.set_fullscreen(on).map_err(|e| e.to_string())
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
    db.with(|c| {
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
        .setup(move |app| {
            let db_path = std::env::var("IPTV_DB")
                .map(PathBuf::from)
                .unwrap_or(app.path().app_data_dir()?.join("iptv.db"));
            let db = Arc::new(Db::init(&db_path)?);
            println!("[app] database {}", db_path.display());
            db.with(|c| c.execute("DELETE FROM reminders WHERE stop <= unixepoch()", []))?;
            if let Some(d) = &dev.data_dir {
                bootstrap_dev_source(&db, d)?;
                println!("[app] dev data: {}", d.display());
            }
            if !dev.allow_network {
                println!("[app] network disabled (dev build)");
            }
            let state = AppState { db, player: OnceLock::new(), dev, importing: Mutex::new(HashSet::new()) };
            let win = app.get_webview_window("main").ok_or("main window missing")?;
            let parent = win.hwnd()?.0 as isize;
            let dll = std::env::current_exe()?.with_file_name("libmpv-2.dll");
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info, list_sources, add_source, delete_source, refresh_source,
            get_groups, get_channels, channel_by_num, get_epg, get_programme, epg_range, search,
            toggle_favourite, list_reminders, toggle_reminder, clear_reminders, get_setting, set_setting,
            play_channel, play_catchup, player_stop, player_command, player_set, player_get,
            video_rect, set_fullscreen
        ])
        .build(tauri::generate_context!())
        .expect("failed to build app")
        .run(|app, ev| {
            if let tauri::RunEvent::Exit = ev {
                if let Some(s) = app.try_state::<AppState>() {
                    if let Some(p) = s.player.get() {
                        p.shutdown();
                    }
                }
            }
        });
}
