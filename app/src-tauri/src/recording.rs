use crate::{catalog, now, source_addr, urls, AppState, Res};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use chrono::TimeZone;
use tauri::{AppHandle, Emitter, Manager};

pub const WARN_SECS: i64 = 10;
pub const MAX_LIVE_SECS: i64 = 6 * 3600;

#[derive(Clone, Debug)]
pub struct Playing {
    pub gen: u64,
    pub source_id: i64,
    pub key: String,
    pub catchup: bool,
}

#[derive(Clone, Debug)]
pub struct Active {
    pub id: i64,
    pub gen: u64,
    pub source_id: i64,
    pub catchup: bool,
    pub start: i64,
    pub stop: i64,
    pub file: PathBuf,
    pub parts: i64,
    pub pause: Option<Arc<Pause>>,
}

#[derive(Default)]
enum PausedFile {
    #[default]
    Closing,
    ThenRun(crate::player::Closed),
    Closed,
}

#[derive(Default)]
pub struct Pause(Mutex<PausedFile>);

impl std::fmt::Debug for Pause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pause")
    }
}

impl Pause {
    fn closed(&self) {
        let before = std::mem::replace(&mut *self.0.lock().unwrap_or_else(|p| p.into_inner()), PausedFile::Closed);
        if let PausedFile::ThenRun(then) = before {
            then();
        }
    }

    fn when_closed(&self, then: crate::player::Closed) {
        let mut file = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(*file, PausedFile::Closed) {
            drop(file);
            then();
        } else {
            *file = PausedFile::ThenRun(then);
        }
    }
}

pub fn set_playing(s: &AppState, p: Playing) {
    if let Ok(mut g) = s.now_playing.lock() {
        if g.as_ref().is_none_or(|old| old.gen < p.gen) {
            *g = Some(p);
        }
    }
}

pub const DIR_KEY: &str = "recordings_dir";
const NO_FOLDER: &str = "choose a recordings folder in Settings first";
const REPLACED: &str = "stopped: the connection was used for something else";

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
    pub leftovers: Option<String>,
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
    let found: Vec<PathBuf> = (1..=parts).filter(|n| !missing.contains(n)).map(|n| file_part(base, n)).collect();
    crate::ts::join(&found, to)?;
    Ok(missing)
}

fn remove_file(p: &Path) -> Result<(), String> {
    match std::fs::remove_file(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} could not be deleted: {e}", p.display())),
        _ => Ok(()),
    }
}

fn remove_files(files: &[PathBuf]) -> Result<(), String> {
    let failed: Vec<String> = files.iter().filter_map(|f| remove_file(f).err()).collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

#[cfg(windows)]
fn check_closed(p: &Path) -> Result<(), String> {
    use std::os::windows::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new().read(true).share_mode(0).open(p) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} is in use: {e}", p.display())),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn check_closed(_p: &Path) -> Result<(), String> {
    Ok(())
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
        check_closed(&file_part(&base, n))?;
    }
    let has_data = |n: i64| std::fs::metadata(file_part(&base, n)).is_ok_and(|m| m.len() > 0);
    let Some(last) = (1..=parts).rev().find(|&n| has_data(n)) else {
        return Err(format!("none of the {parts} parts of {} is on disk", base.display()));
    };
    for n in last + 1..=parts {
        remove_file(&file_part(&base, n))?;
    }
    if last == 1 {
        db.write(|c| c.execute("UPDATE recordings SET parts=1, join_error=NULL WHERE id=?", [id]))?;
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
    db.write(|c| {
        c.execute(
            "UPDATE recordings SET file=?, parts=1, leftovers=?, join_error=? WHERE id=?",
            params![joined.to_string_lossy(), file, note, id],
        )
    })?;
    remove_leftovers(db, id, &base)
}

fn remove_leftovers(db: &crate::db::Db, id: i64, base: &Path) -> Result<(), String> {
    remove_files(&parts_on_disk(base))?;
    db.write(|c| c.execute("UPDATE recordings SET leftovers=NULL WHERE id=?", [id]))?;
    Ok(())
}

fn join_and_note(db: &crate::db::Db, id: i64) {
    if let Err(e) = join_parts(db, id) {
        let msg = format!("the parts could not be joined ({e}); they are kept in the recordings folder");
        if let Err(save) = db.write(|c| c.execute("UPDATE recordings SET join_error=? WHERE id=?", params![msg, id])) {
            eprintln!("[rec] recording {id}: {msg}; saving that failed: {save}");
        }
    }
}

fn join_now(app: &AppHandle, s: &AppState, id: i64) {
    join_and_note(&s.db, id);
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

fn unfinished(c: &Connection) -> rusqlite::Result<Vec<(i64, Option<String>)>> {
    c.execute(
        "UPDATE recordings SET status='done', error=coalesce(error, 'the app closed during this recording'), ended=coalesce(ended, unixepoch())
         WHERE status IN ('recording','paused')",
        [],
    )?;
    let mut st = c.prepare("SELECT id, leftovers FROM recordings WHERE parts>1 OR leftovers IS NOT NULL")?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
    v
}

fn tidy(db: &crate::db::Db, id: i64, leftovers: Option<&str>) {
    match leftovers {
        Some(base) => {
            if let Err(e) = remove_leftovers(db, id, Path::new(base)) {
                eprintln!("[rec] recording {id}: leftover parts could not be removed: {e}");
            }
        }
        None => join_and_note(db, id),
    }
}

pub fn recover(app: &AppHandle) {
    let Some(s) = app.try_state::<AppState>() else { return };
    let rows = match s.db.write(unfinished) {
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
            tidy(&s.db, id, leftovers.as_deref());
            let _ = app.emit("recording-changed", id);
        }
    });
}

const COLS: &str = "id, source_id, ext_key, channel_name, title, start, stop, status, file, error, catchup, ended, parts, join_error, leftovers";

fn rec_from_row(r: &rusqlite::Row) -> rusqlite::Result<Rec> {
    let file: Option<String> = r.get(8)?;
    let folder = file.as_ref().and_then(|f| PathBuf::from(f).parent().map(|p| p.display().to_string()));
    let own: Option<String> = r.get(9)?;
    let join: Option<String> = r.get(13)?;
    let error = match (own, join) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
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
        leftovers: r.get(14)?,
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

fn size_of(file: &Path, parts: i64) -> u64 {
    (1..=parts).filter_map(|n| std::fs::metadata(file_part(file, n)).ok()).map(|m| m.len()).sum()
}

pub fn with_sizes(mut recs: Vec<Rec>) -> Vec<Rec> {
    for r in &mut recs {
        r.size = r.file.as_ref().map(|f| size_of(Path::new(f), r.parts));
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
        return Err(NO_FOLDER.into());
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

fn explain_later(app: &AppHandle, id: i64, source_id: i64, what: &'static str) {
    let app = app.clone();
    std::thread::spawn(move || {
        let s = app.state::<AppState>();
        let Some(e) = crate::account::explain_failure(&s, source_id) else { return };
        let msg = format!("{what}: {e}");
        match s.db.write(|c| c.execute("UPDATE recordings SET error=? WHERE id=?", params![msg, id])) {
            Ok(_) => {
                let _ = app.emit("recording-changed", id);
            }
            Err(e) => eprintln!("[rec] recording {id}: could not save \"{msg}\": {e}"),
        }
    });
}

fn save_status(app: &AppHandle, s: &AppState, id: i64, status: &str, error: Option<&str>) -> Res<()> {
    let r = s.db.write(|c| set_status(c, id, status, error, None));
    let _ = app.emit("recording-changed", id);
    r.map_err(|e| format!("the recording's status could not be saved: {e}"))
}

fn log_failure(id: i64, r: Res<()>) {
    if let Err(e) = r {
        eprintln!("[rec] recording {id}: {e}");
    }
}

fn finish(app: &AppHandle, s: &AppState, only: Option<i64>, status: &str, error: Option<&str>) -> Res<()> {
    let mut slot = s.active_rec.lock().map_err(|_| "lock")?;
    if slot.as_ref().is_none_or(|a| only.is_some_and(|id| a.id != id)) {
        return Ok(());
    }
    let Some(active) = slot.take() else { return Ok(()) };
    let saved = save_status(app, s, active.id, status, error);
    let player = s.player()?;
    player.on_reopen(active.gen, None);
    let joining = app.clone();
    let closed = if active.parts > 1 {
        let id = active.id;
        let join = Box::new(move || join_in_background(&joining, id));
        match &active.pause {
            Some(pause) => {
                pause.when_closed(join);
                Ok(())
            }
            None => player.finish_recording(join),
        }
    } else {
        player.stop_recording()
    };
    saved.and(closed.map_err(|e| format!("the recording could not be closed: {e}")))
}

fn part_after(base: &Path, parts: i64) -> i64 {
    let written = std::fs::metadata(file_part(base, parts)).is_ok_and(|m| m.len() > 0);
    if written {
        parts + 1
    } else {
        parts
    }
}

fn advance(s: &AppState, a: &mut Active) -> Res<()> {
    let next = part_after(&a.file, a.parts);
    s.db.write(|c| c.execute("UPDATE recordings SET parts=?, status='recording' WHERE id=?", params![next, a.id]))?;
    a.parts = next;
    s.player()?.record_to(a.gen, &file_part(&a.file, next))
}

fn on_reconnect(app: &AppHandle, id: i64) {
    let s = app.state::<AppState>();
    let moved = match s.active_rec.lock() {
        Ok(mut slot) => match slot.as_mut().filter(|a| a.id == id && a.pause.is_none()) {
            Some(a) => advance(&s, a),
            None => return,
        },
        Err(_) => return,
    };
    match moved {
        Ok(()) => {
            let _ = app.emit("recording-changed", id);
        }
        Err(e) => {
            let why = format!("stopped early: the recording could not continue after a reconnection ({e})");
            log_failure(id, finish(app, &s, Some(id), "done", Some(&why)));
        }
    }
}

pub fn pause_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let mut slot = s.active_rec.lock().map_err(|_| "lock")?;
    let a = slot.as_mut().ok_or("nothing is being recorded")?;
    if a.pause.is_some() {
        return Err("already paused".into());
    }
    s.db.write(|c| set_status(c, a.id, "paused", None, None))?;
    let pause = Arc::new(Pause::default());
    let closing = pause.clone();
    if let Err(e) = s.player()?.finish_recording(Box::new(move || closing.closed())) {
        return Err(match s.db.write(|c| set_status(c, a.id, "recording", None, None)) {
            Ok(()) => e,
            Err(save) => format!("{e}; and the status could not be restored: {save}"),
        });
    }
    a.pause = Some(pause);
    let _ = app.emit("recording-changed", a.id);
    Ok(())
}

pub fn resume_active(app: &AppHandle, s: &AppState) -> Res<()> {
    let mut slot = s.active_rec.lock().map_err(|_| "lock")?;
    let a = slot.as_mut().ok_or("nothing is being recorded")?;
    if a.pause.is_none() {
        return Err("not paused".into());
    }
    if let Err(e) = advance(s, a) {
        return Err(match s.db.write(|c| set_status(c, a.id, "paused", None, None)) {
            Ok(()) => e,
            Err(save) => format!("{e}; and the status could not be restored: {save}"),
        });
    }
    a.pause = None;
    let _ = app.emit("recording-changed", a.id);
    Ok(())
}

pub fn state(s: &AppState) -> RecState {
    let active = s.active_rec.lock().ok().and_then(|a| a.as_ref().map(|a| (a.id, a.pause.is_some())));
    RecState { id: active.map(|a| a.0), paused: active.is_some_and(|a| a.1) }
}

pub fn stop_active(app: &AppHandle, s: &AppState) -> Res<()> {
    if state(s).id.is_none() {
        return Err("nothing is being recorded".into());
    }
    finish(app, s, None, "done", None)
}

fn start_recording(app: &AppHandle, s: &AppState, active: Active) -> Res<()> {
    let mut slot = s.active_rec.lock().map_err(|_| "lock")?;
    if slot.is_some() {
        return Err("already recording".into());
    }
    let player = s.player()?;
    let (id, gen, live) = (active.id, active.gen, !active.catchup);
    s.db.write(|c| set_status(c, id, "recording", None, Some(&active.file.to_string_lossy())))?;
    player.record_to(gen, &active.file)?;
    *slot = Some(active);
    if live {
        let app = app.clone();
        player.on_reopen(gen, Some(std::sync::Arc::new(move || on_reconnect(&app, id))));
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
    if playing.gen != gen {
        return Err("nothing is playing".into());
    }
    let t = now();
    let (start, stop) = if playing.catchup { (start, stop) } else { (t, t + MAX_LIVE_SECS) };
    let c_dir = s.db.with(dir)?.ok_or(NO_FOLDER)?;
    let ch = s.db.with(|c| catalog::channel_by_key(c, playing.source_id, &playing.key))?.ok_or("channel not found")?;
    let id = s.db.write(|c| {
        c.execute(
            "INSERT INTO recordings(source_id, channel_id, ext_key, channel_name, title, start, stop, status, catchup)
             VALUES(?,?,?,?,?,?,?,'recording',?)",
            params![playing.source_id, ch.id, ch.key, ch.dn, title, start, stop, playing.catchup as i64],
        )?;
        Ok(c.last_insert_rowid())
    })?;
    let file = file_for(&c_dir, &ch.dn, title, start);
    let active = Active { id, gen, source_id: playing.source_id, catchup: playing.catchup, start, stop, file, parts: 1, pause: None };
    if let Err(e) = start_recording(app, s, active) {
        log_failure(id, save_status(app, s, id, "failed", Some(&e)));
        return Err(e);
    }
    let _ = app.emit("recording-changed", id);
    Ok(id)
}

pub fn release_for_playback(app: &AppHandle, s: &AppState) -> Res<()> {
    finish(app, s, None, "done", Some(REPLACED))
}

fn close_stream(app: &AppHandle, s: &AppState, gen: u64) -> Res<()> {
    let player = s.player()?;
    let request = player.request();
    if player.stop_if_current(gen)? {
        let _ = app.emit("recording-stream-closed", request);
    }
    Ok(())
}

pub fn cancel(app: &AppHandle, s: &AppState, id: i64) -> Res<()> {
    let active = s.active_rec.lock().map_err(|_| "lock")?.as_ref().filter(|a| a.id == id).map(|a| a.gen);
    if let Some(gen) = active {
        let _starting = s.scheduled_start.lock().map_err(|_| "lock")?;
        let finished = finish(app, s, Some(id), "done", Some("stopped by you"));
        let stopped = close_stream(app, s, gen);
        return finished.and(stopped);
    }
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    if r.status == "scheduled" || r.status == "queued" {
        save_status(app, s, id, "cancelled", None)?;
    }
    Ok(())
}

pub fn file_of(app: &AppHandle, s: &AppState, id: i64) -> Res<String> {
    let r = s.db.with(|c| get(c, id))?.ok_or("not found")?;
    let f = r.file.ok_or("this recording has no file")?;
    if r.parts > 1 {
        if Joining::running(Path::new(&f)) {
            return Err("this recording is still being joined; try again in a moment".into());
        }
        join_in_background(app, id);
        return Err("the parts of this recording are being joined now; try again in a moment".into());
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

pub fn delete(app: &AppHandle, s: &AppState, id: i64, with_file: bool) -> Res<()> {
    delete_recording(&s.db, id, with_file)?;
    let _ = app.emit("recording-changed", id);
    Ok(())
}

fn delete_recording(db: &crate::db::Db, id: i64, with_file: bool) -> Res<()> {
    let r = db.with(|c| get(c, id))?.ok_or("not found")?;
    if r.status == "recording" || r.status == "paused" {
        return Err("stop the recording before deleting it".into());
    }
    let base = r.leftovers.as_ref().or(r.file.as_ref()).map(PathBuf::from);
    let _claim = match &base {
        Some(b) => Some(Joining::claim(b).ok_or("this recording is still being joined; try again in a moment")?),
        None => None,
    };
    if with_file {
        let r = db.with(|c| get(c, id))?.ok_or("not found")?;
        let files: Vec<PathBuf> = r.file.iter().chain(&r.leftovers).flat_map(|f| parts_on_disk(Path::new(f))).collect();
        remove_files(&files)?;
    }
    db.write(|c| c.execute("DELETE FROM recordings WHERE id=?", [id]))?;
    Ok(())
}

fn channel_of(s: &AppState, r: &Rec) -> Result<(String, i64), String> {
    let key = r.key.clone().ok_or("the channel of this recording could not be identified after an update; schedule it again")?;
    let found: Option<Option<i64>> = s.db.with(|c| {
        c.query_row("SELECT stream_id FROM channels WHERE source_id=? AND ext_key=? ORDER BY sort LIMIT 1", params![r.source_id, key], |x| x.get(0)).optional()
    })?;
    let sid = found.ok_or("the channel of this recording is no longer in the playlist")?;
    Ok((key, sid.ok_or("channel has no stream id")?))
}

fn start_scheduled(app: &AppHandle, s: &AppState, c_dir: &Path, r: &Rec) -> Result<(), String> {
    let (key, sid) = channel_of(s, r)?;
    let src = source_addr(s, r.source_id)?;
    let file = file_for(c_dir, &r.channel, &r.title, r.start);
    let player = s.player()?;
    let url = s.playable(if r.catchup { urls::xtream_catchup(&src.addr, sid, r.start, r.stop) } else { urls::xtream_live(&src.addr, sid, "ts") })?;
    crate::apply_audio_order(s);
    let _starting = s.scheduled_start.lock().map_err(|_| "lock")?;
    let _ = app.emit(
        "recording-started",
        serde_json::json!({ "id": r.id, "sourceId": r.source_id, "key": key, "catchup": r.catchup, "title": r.title, "channel": r.channel, "start": r.start, "stop": r.stop }),
    );
    let loaded = if r.catchup { player.load(&url, None, None) } else { player.load_live(&url, None) };
    let gen = loaded.inspect_err(|e| {
        let _ = app.emit("player-ended", serde_json::json!({ "request": null, "reason": 4, "error": -1, "detail": e }));
    })?;
    set_playing(s, Playing { gen, source_id: r.source_id, key, catchup: r.catchup });
    crate::set_stream_source(s, r.source_id);
    start_recording(app, s, Active { id: r.id, gen, source_id: r.source_id, catchup: r.catchup, start: r.start, stop: r.stop, file, parts: 1, pause: None })?;
    let _ = app.emit("recording-changed", r.id);
    Ok(())
}

const STOPPED_EARLY: &str = "stopped early";
const NOT_PLAYED: &str = "the stream could not be played";

#[derive(Debug, PartialEq)]
struct End {
    status: &'static str,
    error: Option<String>,
    lost: Option<&'static str>,
}

fn missing_allowed(wanted: f64) -> f64 {
    (wanted * 0.05).clamp(10.0, 120.0)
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

fn verdict(a: &Active, session: &crate::player::Session, t: i64) -> Option<End> {
    use crate::player::Outcome::*;
    let why = |what: &str| match &session.detail {
        Some(d) => format!("{what} ({d})"),
        None => what.to_string(),
    };
    if session.gen != a.gen {
        return Some(End { status: "done", error: Some(REPLACED.into()), lost: None });
    }
    let ended = matches!(session.outcome, Finished | Failed | GaveUp | Stopped);
    let over = !a.catchup && t >= a.stop;
    if !ended && !over {
        return None;
    }
    if !session.played {
        return Some(End { status: "failed", error: Some(why(NOT_PLAYED)), lost: Some(NOT_PLAYED) });
    }
    if over && session.outcome == Reconnecting {
        return Some(End { status: "done", error: Some(why("the connection was lost before the end")), lost: None });
    }
    if over {
        return Some(End { status: "done", error: None, lost: None });
    }
    if !a.catchup {
        return Some(End { status: "done", error: Some(why("stopped early: the connection was lost")), lost: Some(STOPPED_EARLY) });
    }
    let wanted = (a.stop - a.start) as f64;
    let got = session.position.unwrap_or(0.0);
    if session.outcome == Finished && got + missing_allowed(wanted) >= wanted {
        return Some(End { status: "done", error: None, lost: None });
    }
    let error = why(&format!("stopped early: the stream ended after {} of {}", span(got), span(wanted)));
    Some(End { status: "done", error: Some(error), lost: Some(STOPPED_EARLY) })
}

fn check_active(app: &AppHandle, s: &AppState, a: &Active, t: i64) {
    let Ok(player) = s.player() else { return };
    let Some(end) = verdict(a, &player.session(), t) else {
        let size = size_of(&a.file, a.parts);
        let _ = app.emit("recording-size", Size { id: a.id, size });
        return;
    };
    log_failure(a.id, finish(app, s, Some(a.id), end.status, end.error.as_deref()));
    if !a.catchup && t >= a.stop {
        log_failure(a.id, close_stream(app, s, a.gen));
    }
    if let Some(what) = end.lost {
        explain_later(app, a.id, a.source_id, what);
    }
}

#[derive(Default)]
struct Schedule {
    warned: HashSet<i64>,
    held_back: HashMap<i64, &'static str>,
}

const BUSY: &str = "missed: another recording was still running";
const NO_FOLDER_SET: &str = "missed: no recordings folder was chosen";
const NOT_RUNNING: &str = "missed: the app was not running at the start time";

impl Schedule {
    fn hold_back(&mut self, rows: &[Rec], t: i64, why: &'static str) {
        self.held_back.extend(rows.iter().filter(|r| is_due(r, t)).map(|r| (r.id, why)));
    }

    fn take_missed(&mut self, rows: &[Rec], t: i64) -> Vec<(i64, &'static str)> {
        let missed = rows.iter().filter(|r| r.status == "scheduled" && !r.catchup && r.stop < t - 60);
        missed.map(|r| (r.id, self.held_back.remove(&r.id).unwrap_or(NOT_RUNNING))).collect()
    }
}

fn is_due(r: &Rec, t: i64) -> bool {
    r.status == "scheduled" && !r.catchup && r.start <= t && t < r.stop
}

fn tick(app: &AppHandle, schedule: &mut Schedule) {
    let s = app.state::<AppState>();
    let t = now();
    let rows = match s.db.with(pending) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[rec] could not read the schedule: {e}");
            vec![]
        }
    };
    for (id, why) in schedule.take_missed(&rows, t) {
        log_failure(id, save_status(app, &s, id, "failed", Some(why)));
    }
    let active = s.active_rec.lock().ok().and_then(|a| a.clone());
    if let Some(a) = active {
        schedule.hold_back(&rows, t, BUSY);
        check_active(app, &s, &a, t);
        return;
    }
    for r in rows.iter().filter(|r| r.status == "scheduled") {
        if !r.catchup && r.start - t <= WARN_SECS && r.start - t > -60 && schedule.warned.insert(r.id) {
            crate::show_main(app);
            let _ = app.emit("recording-warning", Warning { id: r.id, channel: r.channel.clone(), title: r.title.clone(), start: r.start, seconds: (r.start - t).max(0) });
        }
    }
    let c_dir = match s.db.with(dir) {
        Ok(Some(d)) => d,
        Ok(None) => return schedule.hold_back(&rows, t, NO_FOLDER_SET),
        Err(e) => return eprintln!("[rec] could not read the recordings folder setting: {e}"),
    };
    let due = rows.iter().find(|r| is_due(r, t));
    let next = due.or_else(|| {
        let busy = s.player().map(|p| p.is_open()).unwrap_or(true);
        (!busy).then(|| rows.iter().find(|r| r.status == "queued")).flatten()
    });
    if let Some(r) = next {
        if let Err(e) = start_scheduled(app, &s, &c_dir, r) {
            log_failure(r.id, save_status(app, &s, r.id, "failed", Some(&e)));
        }
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut schedule = Schedule::default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if app.try_state::<AppState>().is_none() {
                continue;
            }
            tick(&app, &mut schedule);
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
        db.write(|c| {
            c.execute(
                "INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status, file, parts) VALUES(1, 1, 1, 'TF1', 'News', 0, 60, 'done', ?, ?)",
                params![file.to_string_lossy(), parts],
            )
        })
        .unwrap();
        db
    }

    fn write_clips(base: &Path, parts: &[i64]) {
        for (i, &n) in parts.iter().enumerate() {
            std::fs::copy(crate::ts::tests::fixture(["a.ts", "b.ts"][i % 2]), file_part(base, n)).unwrap();
        }
    }

    fn size_on_disk(files: &[PathBuf]) -> u64 {
        files.iter().map(|f| std::fs::metadata(f).unwrap().len()).sum()
    }

    #[test]
    fn a_missed_recording_says_what_held_it_back() {
        let dir = temp("missed");
        let db = db_with(&dir, &dir.join("rec.ts"), 1);
        db.write(|c| {
            c.execute_batch(
                "INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status) VALUES
                 (2, 1, 1, 'TF1', 'Busy', 100, 200, 'scheduled'), (3, 1, 1, 'TF1', 'Folder', 100, 200, 'scheduled'),
                 (4, 1, 1, 'TF1', 'Closed', 100, 200, 'scheduled'), (5, 1, 1, 'TF1', 'Later', 900, 999, 'scheduled')",
            )
        })
        .unwrap();
        let rows = db.with(pending).unwrap();
        let only = |id: i64| rows.iter().filter(|r| r.id == id).cloned().collect::<Vec<_>>();
        let mut schedule = Schedule::default();
        schedule.hold_back(&only(2), 150, BUSY);
        schedule.hold_back(&only(3), 150, NO_FOLDER_SET);
        schedule.hold_back(&only(5), 150, BUSY);
        assert!(schedule.take_missed(&rows, 250).is_empty());
        assert_eq!(schedule.take_missed(&rows, 261), [(2, BUSY), (3, NO_FOLDER_SET), (4, NOT_RUNNING)]);
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joining_writes_a_new_file_points_the_recording_at_it_then_removes_the_parts() {
        let dir = temp("join");
        let base = dir.join("rec.ts");
        write_clips(&base, &[1, 2, 4]);
        let size = size_on_disk(&parts_on_disk(&base));
        let db = db_with(&dir, &base, 4);
        join_parts(&db, 1).unwrap();
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!(r.parts, 1);
        let file = PathBuf::from(r.file.unwrap());
        assert_eq!(file, joined_path(&base));
        assert_eq!(size_on_disk(&[file]), size);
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
    fn a_failed_join_is_shown_after_the_recordings_own_error_and_cleared_by_a_retry_that_works() {
        let dir = temp("joinerr");
        let base = dir.join("rec.ts");
        write_clips(&base, &[1, 2]);
        std::fs::create_dir_all(joined_path(&base)).unwrap();
        let db = db_with(&dir, &base, 2);
        db.write(|c| c.execute("UPDATE recordings SET error='stopped early'", [])).unwrap();
        for _ in 0..2 {
            join_and_note(&db, 1);
            let error = db.with(|c| get(c, 1)).unwrap().unwrap().error.unwrap();
            assert!(error.starts_with("stopped early; the parts could not be joined"), "{error}");
            assert_eq!(error.matches("could not be joined").count(), 1);
        }
        std::fs::remove_dir(joined_path(&base)).unwrap();
        join_and_note(&db, 1);
        assert_eq!(db.with(|c| get(c, 1)).unwrap().unwrap().error.as_deref(), Some("stopped early"));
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
        db.write(|c| c.execute("UPDATE recordings SET leftovers=? WHERE id=1", [base.to_string_lossy()])).unwrap();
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
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn active(catchup: bool) -> Active {
        Active { id: 1, gen: 7, source_id: 1, catchup, start: 1000, stop: 4600, file: "rec.ts".into(), parts: 1, pause: None }
    }

    fn session(outcome: Outcome, position: Option<f64>) -> Session {
        Session { gen: 7, outcome, played: position.is_some(), position, detail: None }
    }

    fn end(catchup: bool, s: Session, t: i64) -> Option<(&'static str, Option<String>)> {
        verdict(&active(catchup), &s, t).map(|e| (e.status, e.error))
    }

    #[test]
    fn a_live_recording_carries_on_while_the_player_reconnects() {
        assert_eq!(end(false, session(Outcome::Opening, None), 2000), None);
        assert_eq!(end(false, session(Outcome::Reconnecting, Some(10.0)), 2000), None);
        assert_eq!(end(false, session(Outcome::Playing, Some(10.0)), 2000), None);
        assert_eq!(end(false, session(Outcome::GaveUp, Some(10.0)), 2000), Some(("done", Some("stopped early: the connection was lost".into()))));
    }

    #[test]
    fn a_live_recording_ends_on_time_and_says_if_the_connection_was_down() {
        assert_eq!(end(false, session(Outcome::Playing, Some(10.0)), 4600), Some(("done", None)));
        assert_eq!(end(false, session(Outcome::Reconnecting, Some(10.0)), 4600), Some(("done", Some("the connection was lost before the end".into()))));
    }

    #[test]
    fn a_recording_that_never_played_has_failed() {
        for (catchup, outcome, t) in [(false, Outcome::Failed, 2000), (false, Outcome::Opening, 4600), (true, Outcome::Failed, 9999), (true, Outcome::Stopped, 9999)] {
            assert_eq!(end(catchup, session(outcome, None), t), Some(("failed", Some(NOT_PLAYED.into()))), "{outcome:?}");
        }
    }

    #[test]
    fn a_catch_up_recording_is_done_only_when_the_whole_show_came_through() {
        assert_eq!(end(true, session(Outcome::Finished, Some(3550.0)), 9999), Some(("done", None)));
        assert_eq!(end(true, session(Outcome::Finished, Some(600.0)), 9999), Some(("done", Some("stopped early: the stream ended after 10 min of 1 h".into()))));
        assert_eq!(end(true, session(Outcome::Opening, None), 9999), None);
        let short = Active { stop: 1090, ..active(true) };
        assert!(verdict(&short, &session(Outcome::Finished, Some(40.0)), 9999).unwrap().error.is_some());
        assert!(verdict(&short, &session(Outcome::Finished, Some(85.0)), 9999).unwrap().error.is_none());
    }

    #[test]
    fn another_stream_replacing_the_recorded_one_stops_the_recording() {
        let s = Session { gen: 8, ..session(Outcome::Playing, Some(5.0)) };
        assert_eq!(end(false, s, 2000), Some(("done", Some(REPLACED.into()))));
        assert_eq!([span(10.4), span(600.0), span(3600.0), span(5430.0)], ["10 s", "10 min", "1 h", "1 h 31 min"]);
    }

    #[test]
    fn recordings_the_app_was_closed_on_are_finished_and_joined_at_start() {
        let dir = temp("recover");
        let base = dir.join("rec.ts");
        write_clips(&base, &[1, 2]);
        let size = size_on_disk(&parts_on_disk(&base));
        let db = db_with(&dir, &base, 2);
        db.write(|c| c.execute("UPDATE recordings SET status='recording'", [])).unwrap();
        let rows = db.write(unfinished).unwrap();
        assert_eq!(rows, [(1, None)]);
        tidy(&db, 1, None);
        let r = db.with(|c| get(c, 1)).unwrap().unwrap();
        assert_eq!((r.status.as_str(), r.parts, r.error.as_deref()), ("done", 1, Some("the app closed during this recording")));
        assert_eq!(size_on_disk(&[r.file.unwrap().into()]), size);
        assert!(db.write(unfinished).unwrap().is_empty());
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_paused_recording_is_joined_once_its_file_is_closed() {
        let joined = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = || joined.load(std::sync::atomic::Ordering::SeqCst);
        let join = || {
            let joined = joined.clone();
            Box::new(move || {
                joined.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
        };
        let closed_first = Pause::default();
        closed_first.closed();
        closed_first.when_closed(join());
        assert_eq!(count(), 1);

        let stopped_first = Pause::default();
        stopped_first.when_closed(join());
        assert_eq!(count(), 1);
        stopped_first.closed();
        stopped_first.closed();
        assert_eq!(count(), 2);
    }

    #[test]
    fn deleting_waits_for_a_join_and_removes_the_joined_file_and_its_leftovers() {
        let dir = temp("delete");
        let base = dir.join("rec.ts");
        let joined = joined_path(&base);
        for f in [&base, &file_part(&base, 2), &joined] {
            std::fs::write(f, b"x").unwrap();
        }
        let db = db_with(&dir, &joined, 1);
        db.write(|c| c.execute("UPDATE recordings SET leftovers=?", [base.to_string_lossy()])).unwrap();
        let running = Joining::claim(&base).unwrap();
        assert!(delete_recording(&db, 1, true).unwrap_err().contains("still being joined"));
        assert!(joined.exists());
        drop(running);
        delete_recording(&db, 1, true).unwrap();
        assert!(!joined.exists() && parts_on_disk(&base).is_empty());
        assert!(db.with(|c| get(c, 1)).unwrap().is_none());
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
