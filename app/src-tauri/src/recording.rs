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
    pub key: String,
    pub catchup: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Active {
    pub id: i64,
    pub gen: u64,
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
    #[serde(skip)]
    pub key: Option<String>,
    pub channel: String,
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub status: String,
    pub file: Option<String>,
    pub error: Option<String>,
    #[serde(skip)]
    pub join_error: Option<String>,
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

const JOINED: &str = " (joined).ts";

fn joined_path(base: &Path) -> PathBuf {
    let s = base.to_string_lossy().to_string();
    let stem = s.strip_suffix(".ts").unwrap_or(&s);
    PathBuf::from(format!("{stem}{JOINED}"))
}

fn original_of(joined: &Path) -> Option<PathBuf> {
    let s = joined.to_string_lossy().to_string();
    s.strip_suffix(JOINED).map(|stem| PathBuf::from(format!("{stem}.ts")))
}

fn parts_on_disk(base: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if base.is_file() {
        out.push(base.to_path_buf());
    }
    let (Some(dir), Some(name)) = (base.parent(), base.file_name().map(|n| n.to_string_lossy().to_string())) else { return out };
    let stem = name.strip_suffix(".ts").unwrap_or(&name).to_string();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let is_part = n
            .strip_prefix(&format!("{stem} (part "))
            .and_then(|r| r.strip_suffix(").ts"))
            .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()));
        if is_part {
            out.push(e.path());
        }
    }
    out
}

fn copy_parts(base: &Path, parts: i64, to: &Path) -> Result<Vec<i64>, String> {
    let missing: Vec<i64> = (1..=parts).filter(|&n| !file_part(base, n).is_file()).collect();
    let mut out = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for n in (1..=parts).filter(|n| !missing.contains(n)) {
        let p = file_part(base, n);
        let mut f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        let copied = std::io::copy(&mut f, &mut out).map_err(|e| format!("{}: {e}", to.display()))?;
        if copied != len {
            return Err(format!("{}: copied {copied} of {len} bytes", p.display()));
        }
    }
    out.sync_all().map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(missing)
}

fn remove_files(files: &[PathBuf]) -> Result<(), String> {
    let mut failed = vec![];
    for f in files {
        if let Err(e) = remove_released(f) {
            failed.push(e);
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

static JOINING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

struct Joining(PathBuf);

impl Joining {
    fn claim(base: &Path) -> Option<Joining> {
        let mut g = JOINING.lock().ok()?;
        if g.iter().any(|p| p == base) {
            return None;
        }
        g.push(base.to_path_buf());
        Some(Joining(base.to_path_buf()))
    }

    fn running(base: &Path) -> bool {
        JOINING.lock().map(|g| g.iter().any(|p| p == base)).unwrap_or(false)
    }
}

impl Drop for Joining {
    fn drop(&mut self) {
        if let Ok(mut g) = JOINING.lock() {
            g.retain(|p| p != &self.0);
        }
    }
}

pub fn join_parts(db: &crate::db::Db, id: i64) -> Result<(), String> {
    let Some(r) = db.with(|c| get(c, id))? else { return Ok(()) };
    let (Some(file), parts) = (r.file, r.parts) else { return Ok(()) };
    if parts <= 1 {
        return Ok(());
    }
    let base = PathBuf::from(&file);
    let Some(_claim) = Joining::claim(&base) else { return Ok(()) };
    let still = db.with(|c| get(c, id))?.is_some_and(|r| r.parts == parts && r.file.as_deref() == Some(file.as_str()));
    if !still {
        return Ok(());
    }
    for n in 1..=parts {
        wait_released(&file_part(&base, n))?;
    }
    let has_data = |n: i64| std::fs::metadata(file_part(&base, n)).is_ok_and(|m| m.len() > 0);
    let Some(last) = (1..=parts).rev().find(|&n| has_data(n)) else {
        return Err(format!("none of the {parts} parts of {} is on disk", base.display()));
    };
    for n in last + 1..=parts {
        remove_released(&file_part(&base, n))?;
    }
    if last == 1 {
        db.with(|c| c.execute("UPDATE recordings SET parts=1, join_error=NULL WHERE id=?", [id]))?;
        return Ok(());
    }
    let parts = last;
    let joined = joined_path(&base);
    let missing = match copy_parts(&base, parts, &joined) {
        Ok(m) => m,
        Err(e) => {
            if joined.exists() {
                if let Err(rm) = std::fs::remove_file(&joined) {
                    return Err(format!("{e}; the unfinished joined file could not be removed: {rm}"));
                }
            }
            return Err(e);
        }
    };
    let note = (!missing.is_empty()).then(|| {
        let list: Vec<String> = missing.iter().map(i64::to_string).collect();
        format!("part {} of {parts} was missing when the parts were joined", list.join(", "))
    });
    db.with(|c| {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE recordings SET file=?, parts=1, leftovers=?, join_error=? WHERE id=?",
            params![joined.to_string_lossy(), file, note, id],
        )?;
        tx.commit()
    })?;
    remove_leftovers(db, id, &base)
}

fn remove_leftovers(db: &crate::db::Db, id: i64, base: &Path) -> Result<(), String> {
    remove_files(&parts_on_disk(base))?;
    db.with(|c| c.execute("UPDATE recordings SET leftovers=NULL WHERE id=?", [id]))?;
    Ok(())
}

fn join_now(app: &AppHandle, s: &AppState, id: i64) {
    if let Err(e) = join_parts(&s.db, id) {
        let msg = format!("the parts could not be joined ({e}); they are kept in the recordings folder");
        if let Err(db) = s.db.with(|c| c.execute("UPDATE recordings SET join_error=? WHERE id=?", params![msg, id])) {
            eprintln!("[rec] recording {id}: {msg}; saving that failed: {db}");
        }
    }
    let _ = app.emit("recording-changed", id);
}

fn join_in_background(app: &AppHandle, id: i64) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(s) = app.try_state::<AppState>() {
            join_now(&app, &s, id);
        }
    });
}

pub fn recover(app: &AppHandle) {
    let Some(s) = app.try_state::<AppState>() else { return };
    let r = s.db.with(|c| {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "UPDATE recordings SET status='done', error=coalesce(error, 'the app closed during this recording'), ended=coalesce(ended, unixepoch())
             WHERE status IN ('recording','paused')",
            [],
        )?;
        tx.commit()?;
        let mut st = c.prepare("SELECT id, leftovers FROM recordings WHERE parts>1 OR leftovers IS NOT NULL")?;
        let v = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    });
    let rows = match r {
        Ok(v) => v,
        Err(e) => return eprintln!("[rec] could not check unfinished recordings: {e}"),
    };
    if rows.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(s) = app.try_state::<AppState>() else { return };
        for (id, leftovers) in rows {
            match leftovers {
                Some(base) => {
                    if let Err(e) = remove_leftovers(&s.db, id, Path::new(&base)) {
                        eprintln!("[rec] recording {id}: leftover parts could not be removed: {e}");
                    }
                }
                None => join_now(&app, &s, id),
            }
        }
    });
}

const RELEASE_WAIT: Duration = Duration::from_secs(10);
const RELEASE_POLL: Duration = Duration::from_millis(200);

fn wait_released(p: &Path) -> Result<(), String> {
    let deadline = Instant::now() + RELEASE_WAIT;
    let mut last = None;
    while Instant::now() < deadline {
        let size = std::fs::metadata(p).map(|m| m.len()).ok();
        if size.is_none() {
            return Ok(());
        }
        if size == last && not_open_elsewhere(p) {
            return Ok(());
        }
        last = size;
        std::thread::sleep(RELEASE_POLL);
    }
    Err(format!("{} is still being written", p.display()))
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

const COLS: &str = "id, source_id, ext_key, channel_name, title, start, stop, status, file, error, catchup, ended, parts, join_error";

fn rec_from_row(r: &rusqlite::Row) -> rusqlite::Result<Rec> {
    let file: Option<String> = r.get(8)?;
    let folder = file.as_ref().and_then(|f| PathBuf::from(f).parent().map(|p| p.display().to_string()));
    let own: Option<String> = r.get(9)?;
    let join_error: Option<String> = r.get(13)?;
    let error = match (own, &join_error) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or_else(|| b.clone()),
    };
    Ok(Rec {
        id: r.get(0)?,
        source_id: r.get(1)?,
        key: r.get(2)?,
        channel: r.get(3)?,
        title: r.get(4)?,
        start: r.get(5)?,
        stop: r.get(6)?,
        status: r.get(7)?,
        file,
        error,
        join_error,
        catchup: r.get::<_, i64>(10)? != 0,
        ended: r.get(11)?,
        size: None,
        folder,
        parts: r.get::<_, i64>(12)?.max(1),
    })
}

pub fn list(c: &Connection) -> rusqlite::Result<Vec<Rec>> {
    let mut st = c.prepare(&format!("SELECT {COLS} FROM recordings ORDER BY start DESC"))?;
    let v = st.query_map([], rec_from_row)?.collect();
    v
}

fn size_of(r: &Rec) -> Option<u64> {
    r.file.as_ref().map(|f| (1..=r.parts).filter_map(|n| std::fs::metadata(file_part(Path::new(f), n)).ok()).map(|m| m.len()).sum())
}

pub fn with_sizes(mut recs: Vec<Rec>) -> Vec<Rec> {
    for r in &mut recs {
        r.size = size_of(r);
    }
    recs
}

#[derive(Serialize, Clone)]
struct Size {
    id: i64,
    size: u64,
}

fn pending(c: &Connection) -> rusqlite::Result<Vec<Rec>> {
    let mut st = c.prepare(&format!("SELECT {COLS} FROM recordings WHERE status IN ('scheduled','queued') ORDER BY start"))?;
    let v = st.query_map([], rec_from_row)?.collect();
    v
}

pub fn get(c: &Connection, id: i64) -> rusqlite::Result<Option<Rec>> {
    c.query_row(&format!("SELECT {COLS} FROM recordings WHERE id=?"), [id], rec_from_row).optional()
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
    while path.exists() || file_part(&path, 2).exists() || joined_path(&path).exists() {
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
        "INSERT INTO recordings(source_id, channel_id, ext_key, channel_name, title, start, stop, status, catchup)
         VALUES(?,?,?,?,?,?,?,?,?)",
        params![ch.source_id, channel_id, ch.key, ch.dn, title, start, stop, status, catchup as i64],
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

fn save_status(app: &AppHandle, s: &AppState, id: i64, status: &str, error: Option<&str>) {
    if let Err(e) = s.db.with(|c| set_status(c, id, status, error, None)) {
        eprintln!("[rec] recording {id}: could not save status {status}: {e}");
    }
    let _ = app.emit("recording-changed", id);
}

fn release_active(app: &AppHandle, s: &AppState, status: &str, error: Option<&str>) {
    let active = match s.active_rec.lock() {
        Ok(mut a) => a.take(),
        Err(_) => return,
    };
    let Some(active) = active else { return };
    if let Ok(mut p) = s.rec_paused.lock() {
        *p = false;
    }
    let mut error = error.map(str::to_string);
    if let Ok(p) = s.player() {
        p.on_reopen(active.gen, None);
        if let Err(e) = p.set("stream-record", "") {
            error = Some(format!("{}the recording could not be closed cleanly: {e}", error.map(|x| format!("{x}; ")).unwrap_or_default()));
        }
    }
    save_status(app, s, active.id, status, error.as_deref());
    let parts = s.db.with(|c| get(c, active.id)).ok().flatten().map(|r| r.parts).unwrap_or(1);
    if parts > 1 {
        join_in_background(app, active.id);
    }
}

fn part_after(base: &Path, parts: i64) -> i64 {
    let written = std::fs::metadata(file_part(base, parts)).is_ok_and(|m| m.len() > 0);
    if written {
        parts + 1
    } else {
        parts
    }
}

fn next_part(s: &AppState, id: i64) -> Result<(), String> {
    let r = s.db.with(|c| get(c, id))?.ok_or("recording not found")?;
    let file = r.file.ok_or("the recording has no file")?;
    let next = part_after(Path::new(&file), r.parts);
    if next != r.parts {
        s.db.with(|c| c.execute("UPDATE recordings SET parts=? WHERE id=?", params![next, id]))?;
    }
    let player = s.player()?;
    if let Err(e) = player.set("stream-record", &file_part(Path::new(&file), next).to_string_lossy()) {
        return Err(match player.set("stream-record", "") {
            Ok(()) => e,
            Err(stop) => format!("{e}; and the recording could not be stopped: {stop}"),
        });
    }
    Ok(())
}

fn continue_after_reconnect(app: &AppHandle, gen: u64, id: i64) {
    let state = app.state::<AppState>();
    let Ok(player) = state.player() else { return };
    let app = app.clone();
    player.on_reopen(
        gen,
        Some(std::sync::Arc::new(move || {
            let s = app.state::<AppState>();
            if s.rec_paused.lock().map(|p| *p).unwrap_or(false) {
                return;
            }
            match next_part(&s, id) {
                Ok(()) => {
                    let _ = app.emit("recording-changed", id);
                }
                Err(e) => release_active(&app, &s, "done", Some(&format!("stopped early: the recording could not continue after a reconnection ({e})"))),
            }
        })),
    );
}

pub fn pause_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let a = s.active_rec.lock().map_err(|_| "lock")?.ok_or("nothing is being recorded")?;
    if *s.rec_paused.lock().map_err(|_| "lock")? {
        return Err("already paused".into());
    }
    s.player()?.set("stream-record", "")?;
    s.db.with(|c| set_status(c, a.id, "paused", None, None))?;
    *s.rec_paused.lock().map_err(|_| "lock")? = true;
    let _ = app.emit("recording-changed", a.id);
    Ok(())
}

pub fn resume_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let a = s.active_rec.lock().map_err(|_| "lock")?.ok_or("nothing is being recorded")?;
    if !*s.rec_paused.lock().map_err(|_| "lock")? {
        return Err("not paused".into());
    }
    next_part(s, a.id)?;
    s.db.with(|c| set_status(c, a.id, "recording", None, None))?;
    *s.rec_paused.lock().map_err(|_| "lock")? = false;
    let _ = app.emit("recording-changed", a.id);
    Ok(())
}

pub fn state(s: &AppState) -> RecState {
    RecState {
        id: s.active_rec.lock().ok().and_then(|a| a.map(|a| a.id)),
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

fn start_recording(app: &AppHandle, s: &AppState, id: i64, gen: u64, path: &Path, live: bool) -> Result<(), String> {
    let player = s.player()?;
    player.set("stream-record", &path.to_string_lossy())?;
    if let Err(e) = s.db.with(|c| set_status(c, id, "recording", None, Some(&path.to_string_lossy()))) {
        return Err(match player.set("stream-record", "") {
            Ok(()) => e,
            Err(stop) => format!("{e}; and the recording could not be stopped: {stop}"),
        });
    }
    *s.active_rec.lock().map_err(|_| "lock")? = Some(Active { id, gen });
    if live {
        continue_after_reconnect(app, gen, id);
    }
    Ok(())
}

pub fn record_now(app: &AppHandle, s: &AppState, title: &str, start: i64, stop: i64) -> Res<i64> {
    let playing = s.now_playing.lock().map_err(|_| "lock")?.clone().ok_or("nothing is playing")?;
    let player = s.player()?;
    if !player.is_open() {
        return Err("nothing is playing".into());
    }
    if s.active_rec.lock().map_err(|_| "lock")?.is_some() {
        return Err("already recording".into());
    }
    let gen = player.session().gen;
    let t = now();
    let (start, stop) = if playing.catchup { (start, stop) } else { (t, t + MAX_LIVE_SECS) };
    let (c_dir, channel_name, id) = s.db.with(|c| {
        let c_dir = dir(c)?;
        let ch = catalog::channel_by_key(c, playing.source_id, &playing.key)?;
        let Some((c_dir, ch)) = c_dir.zip(ch) else { return Ok(None) };
        c.execute(
            "INSERT INTO recordings(source_id, channel_id, ext_key, channel_name, title, start, stop, status, catchup)
             VALUES(?,?,?,?,?,?,?,'recording',?)",
            params![playing.source_id, ch.id, ch.key, ch.dn, title, start, stop, playing.catchup as i64],
        )?;
        Ok(Some((c_dir, ch.dn, c.last_insert_rowid())))
    })?
    .ok_or("NO_DIR")?;
    let path = file_for(&c_dir, &channel_name, title, start);
    if let Err(e) = start_recording(app, s, id, gen, &path, !playing.catchup) {
        if let Err(db) = s.db.with(|c| set_status(c, id, "failed", Some(&e), None)) {
            eprintln!("[rec] recording {id}: could not save the failure: {db}");
        }
        return Err(e);
    }
    let _ = app.emit("recording-changed", id);
    Ok(id)
}

pub fn release_for_playback(app: &AppHandle, s: &AppState) {
    release_active(app, s, "done", Some("stopped: the connection was used for something else"));
}

pub fn cancel(app: &AppHandle, s: &AppState, id: i64) -> Res<()> {
    let active = s.active_rec.lock().map_err(|_| "lock")?.is_some_and(|a| a.id == id);
    if active {
        release_active(app, s, "done", Some("stopped by you"));
        return s.player()?.stop();
    }
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    if r.status == "scheduled" || r.status == "queued" {
        s.db.with(|c| set_status(c, id, "cancelled", None, None))?;
    }
    let _ = app.emit("recording-changed", id);
    Ok(())
}

pub fn file_of(s: &AppState, id: i64) -> Res<String> {
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    let f = r.file.ok_or("this recording has no file")?;
    if r.parts > 1 {
        if Joining::running(Path::new(&f)) {
            return Err("this recording is still being joined; try again in a moment".into());
        }
        return Err(r.join_error.unwrap_or_else(|| "the parts of this recording are not joined yet".into()));
    }
    if !PathBuf::from(&f).is_file() {
        return Err("the file is no longer on disk".into());
    }
    Ok(f)
}

pub fn shown_file_of(s: &AppState, id: i64) -> Res<String> {
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    let f = r.file.ok_or("this recording has no file")?;
    let base = PathBuf::from(&f);
    parts_on_disk(&base)
        .into_iter()
        .next()
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| "the file is no longer on disk".into())
}

pub fn delete(s: &AppState, id: i64, remove_file: bool) -> Res<()> {
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    if r.status == "recording" || r.status == "paused" {
        return Err("stop the recording before deleting it".into());
    }
    if remove_file {
        if let Some(f) = &r.file {
            let base = PathBuf::from(f);
            let mut files = parts_on_disk(&base);
            if let Some(original) = original_of(&base) {
                files.extend(parts_on_disk(&original));
            }
            files.into_iter().try_for_each(|p| match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} could not be deleted: {e}", p.display())),
                _ => Ok(()),
            })?;
        }
    }
    s.db.with(|c| c.execute("DELETE FROM recordings WHERE id=?", [id]))?;
    Ok(())
}

fn channel_of(s: &AppState, r: &Rec) -> Result<(i64, i64), String> {
    let key = r.key.as_deref().ok_or("the channel of this recording could not be identified after an update; schedule it again")?;
    let found: Option<(i64, Option<i64>)> = s.db.with(|c| {
        c.query_row("SELECT id, stream_id FROM channels WHERE source_id=? AND ext_key=? ORDER BY sort LIMIT 1", params![r.source_id, key], |x| {
            Ok((x.get(0)?, x.get(1)?))
        })
        .optional()
    })?;
    let (id, sid) = found.ok_or("the channel of this recording is no longer in the playlist")?;
    Ok((id, sid.ok_or("channel has no stream id")?))
}

fn start_scheduled(app: &AppHandle, s: &AppState, c_dir: &Path, r: &Rec) -> Result<(), String> {
    let (_, sid) = channel_of(s, r)?;
    let key = r.key.clone().unwrap_or_default();
    let src = source_addr(s, r.source_id)?;
    let path = file_for(c_dir, &r.channel, &r.title, r.start);
    let player = s.player()?;
    crate::apply_audio_order(s);
    let gen = if r.catchup {
        player.load(&s.playable(urls::xtream_catchup(&src.addr, sid, r.start, r.stop))?, None)?
    } else {
        player.load_live(&s.playable(urls::xtream_live(&src.addr, sid, "ts"))?)?
    };
    set_playing(s, Some(Playing { source_id: r.source_id, key: key.clone(), catchup: r.catchup }));
    crate::set_stream_source(s, r.source_id);
    start_recording(app, s, r.id, gen, &path, !r.catchup)?;
    let _ = app.emit(
        "recording-started",
        serde_json::json!({ "id": r.id, "sourceId": r.source_id, "key": key, "catchup": r.catchup, "title": r.title, "channel": r.channel, "start": r.start, "stop": r.stop }),
    );
    Ok(())
}

const CATCHUP_SLACK: f64 = 120.0;

#[derive(Debug, PartialEq)]
enum Verdict {
    Continue,
    Done,
    TimeUp,
    StoppedEarly(String),
    Failed(String),
}

fn span(secs: f64) -> String {
    let s = secs.max(0.0).round() as i64;
    if s < 60 {
        return format!("{s} s");
    }
    let m = (s as f64 / 60.0).round() as i64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

fn verdict(r: &Rec, active: Active, session: &crate::player::Session, t: i64) -> Verdict {
    use crate::player::Outcome::*;
    let why = |what: &str| match &session.detail {
        Some(d) => format!("{what} ({d})"),
        None => what.to_string(),
    };
    if session.gen != active.gen {
        return Verdict::StoppedEarly("stopped: the connection was used for something else".into());
    }
    if !r.catchup {
        if t >= r.stop {
            return Verdict::TimeUp;
        }
        return match session.outcome {
            Idle | Opening | Playing | Reconnecting => Verdict::Continue,
            Finished | Failed | GaveUp | Stopped => Verdict::StoppedEarly(why("stopped early: the connection was lost")),
        };
    }
    let wanted = (r.stop - r.start) as f64;
    match (session.outcome, session.position) {
        (Idle | Opening | Playing | Reconnecting, _) => Verdict::Continue,
        (Finished, Some(got)) if got + CATCHUP_SLACK >= wanted => Verdict::Done,
        (Finished | Failed | GaveUp | Stopped, Some(got)) => {
            Verdict::StoppedEarly(why(&format!("stopped early: the stream ended after {} of {}", span(got), span(wanted))))
        }
        (_, None) => Verdict::Failed(why("the catch-up stream could not be played")),
    }
}

fn check_active(app: &AppHandle, s: &AppState, active: Active, t: i64) {
    let Ok(Some(r)) = s.db.with(|c| get(c, active.id)) else { return };
    let Ok(player) = s.player() else { return };
    match verdict(&r, active, &player.session(), t) {
        Verdict::Continue => {
            if let Some(size) = size_of(&r) {
                let _ = app.emit("recording-size", Size { id: r.id, size });
            }
        }
        Verdict::Done => release_active(app, s, "done", None),
        Verdict::TimeUp => {
            release_active(app, s, "done", None);
            if let Err(e) = player.stop() {
                eprintln!("[rec] the stream could not be stopped after recording {}: {e}", r.id);
            }
        }
        Verdict::StoppedEarly(e) => {
            release_active(app, s, "done", Some(&e));
            explain_later(app, r.id, r.source_id);
        }
        Verdict::Failed(e) => {
            release_active(app, s, "failed", Some(&e));
            explain_later(app, r.id, r.source_id);
        }
    }
}

fn tick(app: &AppHandle, warned: &mut HashSet<i64>) {
    let s = app.state::<AppState>();
    let t = now();
    if let Some(a) = s.active_rec.lock().ok().and_then(|a| *a) {
        check_active(app, &s, a, t);
        return;
    }
    let rows = match s.db.with(pending) {
        Ok(r) => r,
        Err(e) => return eprintln!("[rec] could not read the schedule: {e}"),
    };
    for r in rows.iter().filter(|r| r.status == "scheduled" && !r.catchup && r.stop < t - 60) {
        save_status(app, &s, r.id, "failed", Some("missed: the app was not running at the start time"));
    }
    for r in rows.iter().filter(|r| r.status == "scheduled") {
        if !r.catchup && r.start - t <= WARN_SECS && r.start - t > -60 && warned.insert(r.id) {
            crate::show_main(app);
            let _ = app.emit("recording-warning", Warning { id: r.id, channel: r.channel.clone(), title: r.title.clone(), start: r.start, seconds: (r.start - t).max(0) });
        }
    }
    let c_dir = match s.db.with(dir) {
        Ok(Some(d)) => d,
        _ => return,
    };
    let due = rows.iter().find(|r| r.status == "scheduled" && !r.catchup && r.start <= t && t < r.stop);
    let next = due.or_else(|| {
        let busy = s.player().map(|p| p.is_open()).unwrap_or(true);
        (!busy).then(|| rows.iter().find(|r| r.status == "queued")).flatten()
    });
    if let Some(r) = next {
        if let Err(e) = start_scheduled(app, &s, &c_dir, r) {
            save_status(app, &s, r.id, "failed", Some(&e));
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
    use crate::player::{Outcome, Session};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("altertv-rec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn db_with(dir: &Path, file: &Path, parts: i64) -> crate::db::Db {
        let db = crate::db::Db::init(&dir.join("t.db")).unwrap();
        db.with(|c| {
            c.execute(
                "INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status, file, parts) VALUES(1, 1, 1, 'TF1', 'News', 0, 60, 'done', ?, ?)",
                params![file.to_string_lossy(), parts],
            )
        })
        .unwrap();
        db
    }

    #[test]
    fn joining_writes_a_new_file_points_the_recording_at_it_then_removes_the_parts() {
        let dir = temp("join");
        let base = dir.join("rec.ts");
        std::fs::write(&base, b"one-").unwrap();
        std::fs::write(file_part(&base, 2), b"two-").unwrap();
        std::fs::write(file_part(&base, 4), b"four").unwrap();
        let db = db_with(&dir, &base, 4);
        join_parts(&db, 1).unwrap();
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!(r.parts, 1);
        let file = PathBuf::from(r.file.unwrap());
        assert_eq!(file, joined_path(&base));
        assert_eq!(std::fs::read(&file).unwrap(), b"one-two-four");
        assert!(parts_on_disk(&base).is_empty());
        assert_eq!(r.error.as_deref(), Some("part 3 of 4 was missing when the parts were joined"));
        let leftovers: Option<String> = db.with(|c| c.query_row("SELECT leftovers FROM recordings WHERE id=1", [], |r| r.get(0))).unwrap();
        assert_eq!(leftovers, None);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_join_keeps_every_part_and_the_recording_unchanged() {
        let dir = temp("joinfail");
        let base = dir.join("rec.ts");
        std::fs::write(&base, b"one-").unwrap();
        std::fs::write(file_part(&base, 2), b"two-").unwrap();
        std::fs::create_dir_all(joined_path(&base)).unwrap();
        let db = db_with(&dir, &base, 2);
        assert!(join_parts(&db, 1).is_err());
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!((r.parts, PathBuf::from(r.file.unwrap())), (2, base.clone()));
        assert_eq!(parts_on_disk(&base).len(), 2);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parts_that_never_received_data_are_dropped_not_reported_missing() {
        let dir = temp("trailing");
        let base = dir.join("rec.ts");
        std::fs::write(&base, b"one-").unwrap();
        std::fs::write(file_part(&base, 2), b"").unwrap();
        let db = db_with(&dir, &base, 3);
        join_parts(&db, 1).unwrap();
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!((r.parts, r.error, PathBuf::from(r.file.unwrap())), (1, None, base.clone()));
        assert_eq!(std::fs::read(&base).unwrap(), b"one-");
        assert!(!file_part(&base, 2).exists());
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_part_starts_only_after_the_current_one_has_data() {
        let dir = temp("nextpart");
        let base = dir.join("rec.ts");
        assert_eq!(part_after(&base, 1), 1);
        std::fs::write(&base, b"").unwrap();
        assert_eq!(part_after(&base, 1), 1);
        std::fs::write(&base, b"one-").unwrap();
        assert_eq!(part_after(&base, 1), 2);
        assert_eq!(part_after(&base, 2), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_join_is_shown_after_the_recordings_own_error_and_replaced_on_retry() {
        let dir = temp("joinerr");
        let base = dir.join("rec.ts");
        let db = db_with(&dir, &base, 2);
        db.with(|c| c.execute("UPDATE recordings SET error='stopped early: the connection was lost', join_error='old' WHERE id=1", [])).unwrap();
        db.with(|c| c.execute("UPDATE recordings SET join_error='new' WHERE id=1", [])).unwrap();
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!(r.error.as_deref(), Some("stopped early: the connection was lost; new"));
        assert_eq!(r.join_error.as_deref(), Some("new"));
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joining_with_no_part_on_disk_is_an_error_and_writes_nothing() {
        let dir = temp("joinnone");
        let base = dir.join("rec.ts");
        let db = db_with(&dir, &base, 3);
        assert!(join_parts(&db, 1).unwrap_err().contains("none of the 3 parts"));
        assert!(!joined_path(&base).exists());
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!(r.parts, 3);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leftover_parts_of_a_finished_join_are_removed_and_forgotten() {
        let dir = temp("leftovers");
        let base = dir.join("rec.ts");
        std::fs::write(&base, b"one-").unwrap();
        std::fs::write(file_part(&base, 2), b"two-").unwrap();
        std::fs::write(joined_path(&base), b"one-two-").unwrap();
        let db = db_with(&dir, &joined_path(&base), 1);
        db.with(|c| c.execute("UPDATE recordings SET leftovers=? WHERE id=1", [base.to_string_lossy()])).unwrap();
        remove_leftovers(&db, 1, &base).unwrap();
        assert!(parts_on_disk(&base).is_empty());
        assert!(joined_path(&base).is_file());
        let leftovers: Option<String> = db.with(|c| c.query_row("SELECT leftovers FROM recordings WHERE id=1", [], |r| r.get(0))).unwrap();
        assert_eq!(leftovers, None);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_this_recordings_parts_are_found() {
        let dir = temp("parts");
        let base = dir.join("rec.ts");
        for f in ["rec.ts", "rec (part 2).ts", "rec (part 10).ts", "rec (part x).ts", "rec (2).ts", "rec (2) (part 2).ts"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let mut found: Vec<String> = parts_on_disk(&base).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        found.sort();
        assert_eq!(found, ["rec (part 10).ts", "rec (part 2).ts", "rec.ts"]);
        assert_eq!(original_of(&joined_path(&base)), Some(base));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn rec(catchup: bool) -> Rec {
        Rec {
            id: 1,
            source_id: 1,
            key: Some("k".into()),
            channel: "TF1".into(),
            title: "News".into(),
            start: 1000,
            stop: 1000 + 3600,
            status: "recording".into(),
            file: None,
            error: None,
            join_error: None,
            catchup,
            ended: None,
            size: None,
            folder: None,
            parts: 1,
        }
    }

    fn session(outcome: Outcome, position: Option<f64>) -> Session {
        Session { gen: 7, outcome, position, detail: None }
    }

    const A: Active = Active { id: 1, gen: 7 };

    #[test]
    fn a_live_recording_carries_on_while_the_player_reconnects() {
        assert_eq!(verdict(&rec(false), A, &session(Outcome::Reconnecting, Some(10.0)), 2000), Verdict::Continue);
        assert_eq!(verdict(&rec(false), A, &session(Outcome::Playing, Some(10.0)), 2000), Verdict::Continue);
        assert!(matches!(verdict(&rec(false), A, &session(Outcome::GaveUp, Some(10.0)), 2000), Verdict::StoppedEarly(_)));
        assert_eq!(verdict(&rec(false), A, &session(Outcome::Reconnecting, None), 4600), Verdict::TimeUp);
    }

    #[test]
    fn a_catch_up_recording_is_done_only_when_the_whole_show_came_through() {
        assert_eq!(verdict(&rec(true), A, &session(Outcome::Finished, Some(3550.0)), 9999), Verdict::Done);
        assert!(matches!(verdict(&rec(true), A, &session(Outcome::Finished, Some(600.0)), 9999), Verdict::StoppedEarly(e) if e.contains("after 10 min of 1 h")));
        assert!(matches!(verdict(&rec(true), A, &session(Outcome::Failed, None), 9999), Verdict::Failed(_)));
        assert_eq!(verdict(&rec(true), A, &session(Outcome::Opening, None), 9999), Verdict::Continue);
    }

    #[test]
    fn another_stream_replacing_the_recorded_one_stops_the_recording() {
        let mut s = session(Outcome::Playing, Some(5.0));
        s.gen = 8;
        assert!(matches!(verdict(&rec(false), A, &s, 2000), Verdict::StoppedEarly(e) if e.contains("used for something else")));
        assert_eq!([span(10.4), span(600.0), span(3600.0), span(5430.0)], ["10 s", "10 min", "1 h", "1 h 31 min"]);
    }
}
