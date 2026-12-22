use crate::{catalog, now, source_addr, urls, AppState, Res};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use chrono::TimeZone;
use tauri::{AppHandle, Emitter, Manager};

pub const WARN_SECS: i64 = 10;
pub const MAX_LIVE_SECS: i64 = 6 * 3600;

#[derive(Clone, Debug)]
pub struct Playing {
    pub source_id: i64,
    pub channel_id: i64,
    pub catchup: bool,
}

pub fn set_playing(s: &AppState, p: Option<Playing>) {
    if let Ok(mut g) = s.now_playing.lock() {
        *g = p;
    }
}
pub const DIR_KEY: &str = "recordings_dir";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Rec {
    pub id: i64,
    pub source_id: i64,
    pub channel_id: i64,
    pub channel: String,
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub status: String,
    pub file: Option<String>,
    pub error: Option<String>,
    pub catchup: bool,
    pub ended: Option<i64>,
    pub size: Option<u64>,
    pub folder: Option<String>,
    pub parts: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RecState {
    pub id: Option<i64>,
    pub paused: bool,
}

pub fn file_part(base: &Path, n: i64) -> PathBuf {
    if n <= 1 {
        return base.to_path_buf();
    }
    let s = base.to_string_lossy().to_string();
    let stem = s.strip_suffix(".ts").unwrap_or(&s);
    PathBuf::from(format!("{stem} (part {n}).ts"))
}

fn merge_parts(file: &str, parts: i64) -> Result<(), String> {
    if parts <= 1 {
        return Ok(());
    }
    let base = PathBuf::from(file);
    for n in 1..=parts {
        wait_released(&file_part(&base, n));
    }
    let mut out = std::fs::OpenOptions::new().append(true).create(true).open(&base).map_err(|e| e.to_string())?;
    for n in 2..=parts {
        let p = file_part(&base, n);
        if !p.is_file() {
            continue;
        }
        let mut f = std::fs::File::open(&p).map_err(|e| e.to_string())?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        let copied = std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
        drop(f);
        if copied != len {
            return Err(format!("{}: copied {copied} of {len} bytes", p.display()));
        }
        remove_released(&p)?;
    }
    out.sync_all().map_err(|e| e.to_string())
}

const RELEASE_WAIT: Duration = Duration::from_secs(10);
const RELEASE_POLL: Duration = Duration::from_millis(200);

fn wait_released(p: &Path) {
    let deadline = Instant::now() + RELEASE_WAIT;
    let mut last = None;
    while Instant::now() < deadline {
        let size = std::fs::metadata(p).map(|m| m.len()).ok();
        if size.is_none() {
            return;
        }
        if size == last && not_open_elsewhere(p) {
            return;
        }
        last = size;
        std::thread::sleep(RELEASE_POLL);
    }
}

#[cfg(windows)]
fn not_open_elsewhere(p: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(p).is_ok()
}

#[cfg(not(windows))]
fn not_open_elsewhere(_p: &Path) -> bool {
    true
}

fn remove_released(p: &Path) -> Result<(), String> {
    let deadline = Instant::now() + RELEASE_WAIT;
    loop {
        match std::fs::remove_file(p) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if Instant::now() >= deadline => return Err(format!("{}: {e}", p.display())),
            Err(_) => std::thread::sleep(RELEASE_POLL),
        }
    }
}

pub fn list(c: &Connection) -> rusqlite::Result<Vec<Rec>> {
    let mut st = c.prepare(
        "SELECT id, source_id, channel_id, channel_name, title, start, stop, status, file, error, catchup, ended, parts
         FROM recordings ORDER BY start DESC LIMIT 300",
    )?;
    let v = st
        .query_map([], |r| {
            let file: Option<String> = r.get(8)?;
            let size = file.as_ref().and_then(|f| std::fs::metadata(f).ok()).map(|m| m.len());
            let folder = file.as_ref().and_then(|f| PathBuf::from(f).parent().map(|p| p.display().to_string()));
            Ok(Rec {
                id: r.get(0)?,
                source_id: r.get(1)?,
                channel_id: r.get(2)?,
                channel: r.get(3)?,
                title: r.get(4)?,
                start: r.get(5)?,
                stop: r.get(6)?,
                status: r.get(7)?,
                file,
                error: r.get(9)?,
                catchup: r.get::<_, i64>(10)? != 0,
                ended: r.get(11)?,
                size,
                folder,
                parts: r.get::<_, i64>(12)?.max(1),
            })
        })?
        .collect();
    v
}

pub fn get(c: &Connection, id: i64) -> rusqlite::Result<Option<Rec>> {
    Ok(list(c)?.into_iter().find(|r| r.id == id))
}

pub fn set_status(c: &Connection, id: i64, status: &str, error: Option<&str>, file: Option<&str>) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE recordings SET status=?, error=coalesce(?, error), file=coalesce(?, file),
           ended=CASE WHEN ? IN ('done','failed','cancelled') THEN unixepoch() ELSE ended END WHERE id=?",
        params![status, error, file, status, id],
    )?;
    Ok(())
}

fn sanitize(s: &str, max: usize) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.,()'".contains(c) { c } else { '_' })
        .collect();
    let t = t.trim().trim_matches('.').to_string();
    if t.is_empty() {
        "recording".into()
    } else {
        t.chars().take(max).collect::<String>().trim_end().trim_end_matches('.').to_string()
    }
}

pub fn dir(c: &Connection) -> rusqlite::Result<Option<PathBuf>> {
    let v: Option<String> = c.query_row("SELECT v FROM settings WHERE k=?", [DIR_KEY], |r| r.get(0)).optional()?;
    Ok(v.filter(|s| !s.trim().is_empty()).map(PathBuf::from))
}

fn file_for(dir: &Path, channel: &str, title: &str, start: i64) -> PathBuf {
    let stamp = chrono::Local
        .timestamp_opt(start, 0)
        .single()
        .map(|t| t.format("%Y-%m-%d %H-%M").to_string())
        .unwrap_or_else(|| start.to_string());
    let name = format!("{} {} - {}", sanitize(&stamp, 20), sanitize(channel, 60), sanitize(title, 100));
    let mut path = dir.join(format!("{name}.ts"));
    let mut n = 2;
    while path.exists() || file_part(&path, 2).exists() {
        path = dir.join(format!("{name} ({n}).ts"));
        n += 1;
    }
    path
}

pub fn schedule(c: &Connection, channel_id: i64, title: &str, start: i64, stop: i64) -> Res<i64> {
    if dir(c).map_err(|e| e.to_string())?.is_none() {
        return Err("NO_DIR".into());
    }
    let ch = catalog::channel(c, channel_id).map_err(|e| e.to_string())?.ok_or("channel not found")?;
    if stop <= start {
        return Err("programme has no length".into());
    }
    let t = now();
    if start <= t && t < stop {
        return Err("this show is on now; record it from the guide once it has ended, or pick an upcoming show".into());
    }
    let catchup = stop <= t;
    if catchup {
        if ch.archive_days <= 0 {
            return Err("this channel has no catchup, so this show cannot be recorded".into());
        }
        if t - start > ch.archive_days * 86400 {
            return Err("this show is older than the channel's catchup".into());
        }
    }
    let status = if catchup { "queued" } else { "scheduled" };
    c.execute(
        "INSERT INTO recordings(source_id, channel_id, channel_name, title, start, stop, status, catchup)
         VALUES(?,?,?,?,?,?,?,?)",
        params![ch.source_id, channel_id, ch.dn, title, start, stop, status, catchup as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(c.last_insert_rowid())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Warning {
    id: i64,
    channel: String,
    title: String,
    start: i64,
    seconds: i64,
}

fn explain_later(app: &AppHandle, id: i64, source_id: i64) {
    let app = app.clone();
    std::thread::spawn(move || {
        let s = app.state::<AppState>();
        let Some(e) = crate::account::explain_failure(&s, source_id) else { return };
        let msg = format!("stopped early: {e}");
        if s.db.with(|c| c.execute("UPDATE recordings SET error=? WHERE id=?", rusqlite::params![msg, id])).is_ok() {
            let _ = app.emit("recording-changed", id);
        }
    });
}

fn release_active(app: &AppHandle, s: &AppState, status: &str, error: Option<&str>) {
    let id = {
        let mut a = match s.active_rec.lock() {
            Ok(a) => a,
            Err(_) => return,
        };
        a.take()
    };
    let Some(id) = id else { return };
    if let Ok(mut p) = s.rec_paused.lock() {
        *p = false;
    }
    if let Ok(p) = s.player() {
        let _ = p.set("stream-record", "");
    }
    let parts = match s.db.conn.lock() {
        Ok(c) => {
            let _ = set_status(&c, id, status, error, None);
            get(&c, id).ok().flatten().map(|r| (r.file, r.parts))
        }
        Err(_) => None,
    };
    if let Some((Some(file), parts)) = parts {
        if status == "done" && parts > 1 {
            let db = s.db.clone();
            let app = app.clone();
            std::thread::spawn(move || {
                match merge_parts(&file, parts) {
                    Ok(()) => {
                        if let Ok(c) = db.conn.lock() {
                            let _ = c.execute("UPDATE recordings SET parts=1 WHERE id=?", [id]);
                        }
                    }
                    Err(e) => eprintln!("[rec] could not join the parts of recording {id}: {e}"),
                }
                let _ = app.emit("recording-changed", id);
            });
        }
    }
    let _ = app.emit("recording-changed", id);
}

pub fn pause_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let id = s.active_rec.lock().map_err(|_| "lock")?.ok_or("nothing is being recorded")?;
    if *s.rec_paused.lock().map_err(|_| "lock")? {
        return Err("already paused".into());
    }
    s.player()?.set("stream-record", "")?;
    {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        set_status(&c, id, "paused", None, None).map_err(|e| e.to_string())?;
    }
    *s.rec_paused.lock().map_err(|_| "lock")? = true;
    let _ = app.emit("recording-changed", id);
    Ok(())
}

pub fn resume_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let id = s.active_rec.lock().map_err(|_| "lock")?.ok_or("nothing is being recorded")?;
    if !*s.rec_paused.lock().map_err(|_| "lock")? {
        return Err("not paused".into());
    }
    let (file, parts) = {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        let r = get(&c, id).map_err(|e| e.to_string())?.ok_or("not found")?;
        (r.file.ok_or("no file")?, r.parts)
    };
    let next = parts + 1;
    let path = file_part(&PathBuf::from(&file), next);
    s.player()?.set("stream-record", &path.to_string_lossy())?;
    {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        c.execute("UPDATE recordings SET status='recording', parts=? WHERE id=?", params![next, id]).map_err(|e| e.to_string())?;
    }
    *s.rec_paused.lock().map_err(|_| "lock")? = false;
    let _ = app.emit("recording-changed", id);
    Ok(())
}

pub fn state(s: &AppState) -> RecState {
    RecState {
        id: s.active_rec.lock().ok().and_then(|a| *a),
        paused: s.rec_paused.lock().map(|p| *p).unwrap_or(false),
    }
}

pub fn stop_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let active = s.active_rec.lock().map_err(|_| "lock")?.is_some();
    if !active {
        return Err("nothing is being recorded".into());
    }
    release_active(app, s, "done", None);
    Ok(())
}

pub fn record_now(app: &AppHandle, s: &AppState, title: &str, start: i64, stop: i64) -> Res<i64> {
    let playing = s.now_playing.lock().map_err(|_| "lock")?.clone().ok_or("nothing is playing")?;
    if !s.player()?.is_open() {
        return Err("nothing is playing".into());
    }
    if s.active_rec.lock().map_err(|_| "lock")?.is_some() {
        return Err("already recording".into());
    }
    let t = now();
    let (start, stop) = if playing.catchup { (start, stop) } else { (t, t + MAX_LIVE_SECS) };
    let (c_dir, channel_name, id) = {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        let c_dir = dir(&c).map_err(|e| e.to_string())?.ok_or("NO_DIR")?;
        let ch = catalog::channel(&c, playing.channel_id).map_err(|e| e.to_string())?.ok_or("channel not found")?;
        c.execute(
            "INSERT INTO recordings(source_id, channel_id, channel_name, title, start, stop, status, catchup)
             VALUES(?,?,?,?,?,?,'recording',?)",
            params![playing.source_id, playing.channel_id, ch.dn, title, start, stop, playing.catchup as i64],
        )
        .map_err(|e| e.to_string())?;
        (c_dir, ch.dn, c.last_insert_rowid())
    };
    let path = file_for(&c_dir, &channel_name, title, start);
    if let Err(e) = s.player()?.set("stream-record", &path.to_string_lossy()) {
        if let Ok(c) = s.db.conn.lock() {
            let _ = set_status(&c, id, "failed", Some(&e), None);
        }
        return Err(e);
    }
    if let Ok(c) = s.db.conn.lock() {
        let _ = set_status(&c, id, "recording", None, Some(&path.to_string_lossy()));
    }
    *s.active_rec.lock().map_err(|_| "lock")? = Some(id);
    let _ = app.emit("recording-changed", id);
    Ok(id)
}

pub fn release_for_playback(app: &AppHandle, s: &AppState) {
    release_active(app, s, "done", Some("stopped: the connection was used for something else"));
}

pub fn cancel(app: &AppHandle, s: &AppState, id: i64) -> Res<()> {
    let active = s.active_rec.lock().map_err(|_| "lock")?.is_some_and(|a| a == id);
    if active {
        release_active(app, s, "done", Some("stopped by you"));
        if let Ok(p) = s.player() {
            let _ = p.stop();
        }
        return Ok(());
    }
    let c = s.db.conn.lock().map_err(|_| "lock")?;
    let r = get(&c, id).map_err(|e| e.to_string())?.ok_or("not found")?;
    if r.status == "scheduled" || r.status == "queued" {
        set_status(&c, id, "cancelled", None, None).map_err(|e| e.to_string())?;
    }
    drop(c);
    let _ = app.emit("recording-changed", id);
    Ok(())
}

pub fn file_of(s: &AppState, id: i64) -> Res<String> {
    let c = s.db.conn.lock().map_err(|_| "lock")?;
    let r = get(&c, id).map_err(|e| e.to_string())?.ok_or("not found")?;
    let f = r.file.ok_or("this recording has no file")?;
    if !PathBuf::from(&f).is_file() {
        return Err("the file is no longer on disk".into());
    }
    Ok(f)
}

pub fn delete(s: &AppState, id: i64, remove_file: bool) -> Res<()> {
    let c = s.db.conn.lock().map_err(|_| "lock")?;
    let r = get(&c, id).map_err(|e| e.to_string())?.ok_or("not found")?;
    if r.status == "recording" || r.status == "paused" {
        return Err("stop the recording before deleting it".into());
    }
    if remove_file {
        if let Some(f) = &r.file {
            for n in 1..=r.parts {
                let _ = std::fs::remove_file(file_part(&PathBuf::from(f), n));
            }
        }
    }
    c.execute("DELETE FROM recordings WHERE id=?", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

fn stream_id(s: &AppState, channel_id: i64) -> Result<i64, String> {
    let sid: Option<i64> = {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        c.query_row("SELECT stream_id FROM channels WHERE id=?", [channel_id], |x| x.get(0)).map_err(|e| e.to_string())?
    };
    sid.ok_or_else(|| "channel has no stream id".to_string())
}

fn start_live(app: &AppHandle, s: &AppState, c_dir: &Path, r: &Rec) -> Result<(), String> {
    let sid = stream_id(s, r.channel_id)?;
    let src = source_addr(s, r.source_id)?;
    let url = s.playable(urls::xtream_live(&src.addr, sid, "ts"))?;
    let path = file_for(c_dir, &r.channel, &r.title, r.start);
    let player = s.player()?;
    crate::apply_audio_order(s);
    player.load_live(&url)?;
    set_playing(s, Some(Playing { source_id: r.source_id, channel_id: r.channel_id, catchup: false }));
    crate::set_stream_source(s, r.source_id);
    player.set("stream-record", &path.to_string_lossy())?;
    mark_started(app, s, r, &path)
}

fn start_catchup(app: &AppHandle, s: &AppState, c_dir: &Path, r: &Rec) -> Result<(), String> {
    let sid = stream_id(s, r.channel_id)?;
    let src = source_addr(s, r.source_id)?;
    let url = s.playable(urls::xtream_catchup(&src.addr, sid, r.start, r.stop))?;
    let path = file_for(c_dir, &r.channel, &r.title, r.start);
    let player = s.player()?;
    crate::apply_audio_order(s);
    player.load(&url, None)?;
    set_playing(s, Some(Playing { source_id: r.source_id, channel_id: r.channel_id, catchup: true }));
    crate::set_stream_source(s, r.source_id);
    player.set("stream-record", &path.to_string_lossy())?;
    mark_started(app, s, r, &path)
}

fn mark_started(app: &AppHandle, s: &AppState, r: &Rec, path: &Path) -> Result<(), String> {
    {
        let c = s.db.conn.lock().map_err(|_| "lock")?;
        set_status(&c, r.id, "recording", None, Some(&path.to_string_lossy())).map_err(|e| e.to_string())?;
    }
    *s.active_rec.lock().map_err(|_| "lock")? = Some(r.id);
    let key: String = s
        .db
        .with(|c| c.query_row("SELECT ext_key FROM channels WHERE id=?", [r.channel_id], |x| x.get(0)))
        .unwrap_or_default();
    let _ = app.emit(
        "recording-started",
        serde_json::json!({ "id": r.id, "sourceId": r.source_id, "key": key, "catchup": r.catchup, "title": r.title, "channel": r.channel }),
    );
    Ok(())
}

fn tick(app: &AppHandle, warned: &mut HashSet<i64>) {
    let s = app.state::<AppState>();
    let t = now();
    let rows = match s.db.conn.lock().map_err(|_| "lock".to_string()).and_then(|c| list(&c).map_err(|e| e.to_string())) {
        Ok(r) => r,
        Err(_) => return,
    };
    let active = s.active_rec.lock().ok().and_then(|a| *a);

    if let Some(id) = active {
        if let Some(r) = rows.iter().find(|r| r.id == id) {
            if !r.catchup && t >= r.stop {
                release_active(app, &s, "done", None);
                if let Ok(p) = s.player() {
                    let _ = p.stop();
                }
            } else if s.player().map(|p| !p.is_open()).unwrap_or(true) {
                let finished = t >= r.stop - 30;
                if finished {
                    release_active(app, &s, "done", None);
                } else {
                    release_active(app, &s, "done", Some("stopped early (connection lost or changed)"));
                    explain_later(app, id, r.source_id);
                }
            }
        }
        return;
    }

    for r in rows.iter().filter(|r| r.status == "scheduled" && !r.catchup && r.stop < t - 60) {
        if let Ok(c) = s.db.conn.lock() {
            let _ = set_status(&c, r.id, "failed", Some("missed: the app was not running at the start time"), None);
        }
        let _ = app.emit("recording-changed", r.id);
    }
    for r in rows.iter().filter(|r| r.status == "scheduled") {
        if !r.catchup && r.start - t <= WARN_SECS && r.start - t > -60 && warned.insert(r.id) {
            crate::show_main(app);
        let _ = app.emit("recording-warning", Warning { id: r.id, channel: r.channel.clone(), title: r.title.clone(), start: r.start, seconds: (r.start - t).max(0) });
        }
    }
    let c_dir = match s.db.conn.lock().map_err(|_| "lock".to_string()).and_then(|c| dir(&c).map_err(|e| e.to_string())) {
        Ok(Some(d)) => d,
        _ => return,
    };
    let due = rows.iter().find(|r| r.status == "scheduled" && !r.catchup && r.start <= t && t < r.stop);
    if let Some(r) = due {
        if let Err(e) = start_live(app, &s, &c_dir, r) {
            if let Ok(c) = s.db.conn.lock() {
                let _ = set_status(&c, r.id, "failed", Some(&e), None);
            }
            let _ = app.emit("recording-changed", r.id);
        }
        return;
    }
    let player_busy = s.player().map(|p| p.is_open()).unwrap_or(true);
    if player_busy {
        return;
    }
    if let Some(r) = rows.iter().find(|r| r.status == "queued") {
        if let Err(e) = start_catchup(app, &s, &c_dir, r) {
            if let Ok(c) = s.db.conn.lock() {
                let _ = set_status(&c, r.id, "failed", Some(&e), None);
            }
            let _ = app.emit("recording-changed", r.id);
        }
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut warned = HashSet::new();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if app.try_state::<AppState>().is_none() {
                continue;
            }
            tick(&app, &mut warned);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_parts_appends_in_order_and_removes_parts() {
        let dir = std::env::temp_dir().join(format!("altertv-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("rec.ts");
        std::fs::write(&base, b"one-").unwrap();
        std::fs::write(file_part(&base, 2), b"two-").unwrap();
        std::fs::write(file_part(&base, 4), b"four").unwrap();
        merge_parts(&base.to_string_lossy(), 4).unwrap();
        assert_eq!(std::fs::read(&base).unwrap(), b"one-two-four");
        for n in 2..=4 {
            assert!(!file_part(&base, n).exists());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
