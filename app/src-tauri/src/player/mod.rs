mod mpv;
mod window;

pub use mpv::Event;
use mpv::Mpv;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const PIP_EXIT_MESSAGE: &str = "altertv-pip-exit";
const PIP_MODE_MESSAGE: &str = "altertv-pip-mode";
#[cfg(target_os = "macos")]
const PIP_SCRIPT: &str = "pip-controls.lua";
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const RECONNECT_WAITS: [u64; 3] = [5, 10, 20];
const STABLE_SECS: u64 = 30;

#[derive(Default)]
struct Retry {
    attempts: usize,
    was_playing: bool,
    connected_at: Option<Instant>,
}

#[cfg(windows)]
const WINDOW_ID: &str = "window-id";
const LOG_ERROR: i32 = 20;
const LOG_WARN: i32 = 30;
const INPUT_MODULES: [&str; 6] = ["ffmpeg", "ffmpeg/demuxer", "lavf", "demux", "stream", "cache"];
const OUTPUT_MODULES: [&str; 7] = ["ffmpeg/video", "ffmpeg/audio", "vd", "ad", "vo", "ao", "recorder"];

fn is_stream_problem(level: i32, module: &str) -> bool {
    let output = OUTPUT_MODULES.iter().any(|m| module == *m || module.strip_prefix(m).is_some_and(|rest| rest.starts_with('/')));
    !output && (level <= LOG_ERROR || (level <= LOG_WARN && INPUT_MODULES.contains(&module)))
}
const END_EOF: i32 = 0;
const END_STOP: i32 = 2;
const END_QUIT: i32 = 3;
const END_ERROR: i32 = 4;
const END_REDIRECT: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Idle,
    Opening,
    Playing,
    Reconnecting,
    Finished,
    Failed,
    GaveUp,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub gen: u64,
    pub outcome: Outcome,
    pub position: Option<f64>,
    pub detail: Option<String>,
}

pub type ReopenHook = Arc<dyn Fn() + Send + Sync>;

pub struct PlayerConfig {
    pub user_agent: String,
    pub read_ahead_mib: u32,
}

struct Connection {
    open: Mutex<bool>,
    cv: Condvar,
}

pub struct Player {
    mpv: Arc<Mpv>,
    conn: Arc<Connection>,
    load_lock: Mutex<()>,
    running: Arc<AtomicBool>,
    parent: isize,
    gen: AtomicU64,
    live_url: Mutex<Option<String>>,
    retry: Mutex<Retry>,
    log_tail: Mutex<Option<String>>,
    own_closed: Mutex<Option<Instant>>,
    session: Mutex<Session>,
    reopen_hook: Mutex<Option<(u64, ReopenHook)>>,
}

#[derive(Serialize, Clone)]
pub struct Stats {
    pub props: serde_json::Map<String, serde_json::Value>,
}

const STRING_PROPS: &[&str] = &[
    "media-title", "time-pos", "duration", "pause", "idle-active", "paused-for-cache",
    "width", "height", "container-fps", "estimated-vf-fps", "video-codec", "video-format",
    "video-params/pixelformat", "video-params/gamma", "video-params/primaries", "hwdec-current",
    "audio-codec-name", "audio-params/channel-count", "audio-params/samplerate", "aid", "sid",
    "video-bitrate", "audio-bitrate", "cache-speed", "demuxer-cache-duration",
    "frame-drop-count", "decoder-frame-drop-count", "avsync", "current-vo",
    "display-width", "display-height", "display-fps", "file-format", "volume", "mute",
];
const JSON_PROPS: &[&str] = &["demuxer-cache-state", "track-list"];

impl Player {
    pub fn start(app: &AppHandle, parent: isize, dll: &std::path::Path, cfg: &PlayerConfig) -> Result<Arc<Self>, String> {
        let m = Arc::new(Mpv::load(dll)?);
        #[cfg(windows)]
        let wid = (parent as usize as u32).to_string();
        #[cfg(not(any(windows, target_os = "macos")))]
        let wid = (parent as usize).to_string();
        let read_ahead = format!("{}MiB", cfg.read_ahead_mib);
        #[cfg(target_os = "macos")]
        let pip_script = dll.with_file_name(PIP_SCRIPT).to_string_lossy().into_owned();
        #[allow(unused_mut)]
        let mut options: Vec<(&str, &str)> = vec![
            ("vo", "gpu-next"),
            ("hwdec", "auto-safe"),
            ("idle", "yes"),
            ("force-window", "yes"),
            ("keep-open", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("input-cursor", "no"),
            ("cursor-autohide", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("background-color", "#000000"),
            ("cache", "yes"),
            ("demuxer-max-bytes", &read_ahead),
            ("demuxer-max-back-bytes", "8MiB"),
            ("network-timeout", "15"),
            ("user-agent", &cfg.user_agent),
            ("terminal", "no"),
            ("ytdl", "no"),
            ("load-scripts", "no"),
            ("alang", "fre,fra,fr,eng,en"),
            ("slang", ""),
        ];
        #[cfg(not(target_os = "macos"))]
        options.push(("wid", &wid));
        #[cfg(windows)]
        options.push(("gpu-context", "d3d11"));
        #[cfg(target_os = "macos")]
        options.extend([
            ("title", window::MPV_WINDOW_TITLE),
            ("border", "no"),
            ("geometry", "320x180"),
            ("auto-window-resize", "no"),
            ("keepaspect-window", "no"),
            ("window-dragging", "yes"),
            ("input-cursor", "yes"),
            ("native-fs", "no"),
            ("focus-on", "never"),
        ]);
        #[cfg(target_os = "macos")]
        if std::path::Path::new(&pip_script).exists() {
            options.push(("scripts", &pip_script));
        } else {
            eprintln!("[player] {PIP_SCRIPT} not found; picture in picture will have no controls");
        }
        for (k, v) in options {
            m.set_option(k, v)?;
        }
        for k in ["load-stats-overlay", "load-console", "load-auto-profiles", "load-select", "load-commands", "load-positioning", "load-context-menu"] {
            let _ = m.set_option(k, "no");
        }
        m.init("info")?;
        #[cfg(windows)]
        m.observe(WINDOW_ID)?;
        #[cfg(target_os = "macos")]
        if let Err(e) = m.command(&["keybind", "MBTN_LEFT_DBL", &format!("script-message {PIP_EXIT_MESSAGE}")]) {
            eprintln!("[player] picture in picture double-click: {e}");
        }

        let p = Arc::new(Player {
            mpv: m,
            conn: Arc::new(Connection { open: Mutex::new(false), cv: Condvar::new() }),
            load_lock: Mutex::new(()),
            running: Arc::new(AtomicBool::new(true)),
            parent,
            gen: AtomicU64::new(0),
            live_url: Mutex::new(None),
            retry: Mutex::new(Retry::default()),
            log_tail: Mutex::new(None),
            own_closed: Mutex::new(None),
            session: Mutex::new(Session { gen: 0, outcome: Outcome::Idle, position: None, detail: None }),
            reopen_hook: Mutex::new(None),
        });
        p.spawn_event_thread(app.clone());
        p.spawn_stats_thread(app.clone());
        Ok(p)
    }

    fn spawn_event_thread(self: &Arc<Self>, app: AppHandle) {
        let me = self.clone();
        std::thread::spawn(move || loop {
            let ev = me.mpv.wait_event(0.5);
            match &ev {
                Event::Log { level, prefix, text } => {
                    println!("[mpv] [{prefix}] {text}");
                    if is_stream_problem(*level, prefix) {
                        if let Ok(mut t) = me.log_tail.lock() {
                            if text.contains("HTTP error") || t.is_none() {
                                *t = Some(text.clone());
                            }
                        }
                    }
                }
                Event::StartFile => {
                    me.set_open(true);
                    if let Ok(mut t) = me.log_tail.lock() {
                        *t = None;
                    }
                }
                Event::FileLoaded => {
                    if let Ok(mut r) = me.retry.lock() {
                        r.was_playing = true;
                        r.connected_at = Some(Instant::now());
                    }
                    me.set_outcome(Outcome::Playing, None);
                }
                Event::EndFile { reason, .. } if *reason == END_REDIRECT => {}
                Event::EndFile { reason, error } => {
                    let detail = me.log_tail.lock().ok().and_then(|mut t| t.take());
                    if let Ok(mut r) = me.retry.lock() {
                        if let Some(t) = r.connected_at.take() {
                            if let Ok(mut c) = me.own_closed.lock() {
                                *c = Some(Instant::now());
                            }
                            if t.elapsed() >= Duration::from_secs(STABLE_SECS) {
                                r.attempts = 0;
                            }
                        }
                    }
                    if me.should_reconnect(*reason) {
                        me.set_outcome(Outcome::Reconnecting, detail.clone());
                        me.set_open(false);
                        me.schedule_reconnect(&app, detail);
                    } else {
                        let outcome = match *reason {
                            END_EOF => Outcome::Finished,
                            END_STOP | END_QUIT => Outcome::Stopped,
                            _ => Outcome::Failed,
                        };
                        me.set_outcome(outcome, detail.clone());
                        me.set_open(false);
                        let _ = app.emit("player-ended", serde_json::json!({ "reason": reason, "error": error, "detail": detail }));
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                Event::VideoReconfig => me.keep_video_below(),
                #[cfg(windows)]
                Event::PropertyChange(name) if name == WINDOW_ID => me.keep_video_below(),
                Event::ClientMessage(args) if args.first().map(String::as_str) == Some(PIP_EXIT_MESSAGE) => {
                    if let Err(e) = me.set_pip(false) {
                        eprintln!("[player] leaving picture in picture: {e}");
                    }
                    let _ = app.emit("pip-changed", me.pip_active());
                }
                _ => {}
            }
            if let Some(name) = ev.name() {
                let _ = app.emit("player-event", name);
            }
            if ev == Event::Shutdown || !me.running.load(Ordering::SeqCst) {
                me.set_open(false);
                break;
            }
        });
    }

    fn spawn_stats_thread(self: &Arc<Self>, app: AppHandle) {
        let me = self.clone();
        std::thread::spawn(move || {
            while me.running.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1000));
                if !me.is_open() {
                    continue;
                }
                if let Some(pos) = me.mpv.get("time-pos").and_then(|v| v.parse::<f64>().ok()) {
                    if let Ok(mut s) = me.session.lock() {
                        s.position = Some(pos);
                    }
                }
                let mut props = serde_json::Map::new();
                for k in STRING_PROPS {
                    if let Some(v) = me.mpv.get(k) {
                        let v = if *k == "media-title" { crate::redact::redact(&v) } else { v };
                        props.insert((*k).into(), serde_json::Value::String(v));
                    }
                }
                for k in JSON_PROPS {
                    if let Some(v) = me.mpv.get(k).and_then(|s| serde_json::from_str(&s).ok()) {
                        props.insert((*k).into(), v);
                    }
                }
                let _ = app.emit("player-stats", Stats { props });
            }
        });
    }

    fn set_outcome(&self, outcome: Outcome, detail: Option<String>) {
        if let Ok(mut s) = self.session.lock() {
            s.outcome = outcome;
            if detail.is_some() {
                s.detail = detail;
            }
        }
    }

    fn begin_session(&self, gen: u64) {
        if let Ok(mut s) = self.session.lock() {
            *s = Session { gen, outcome: Outcome::Opening, position: None, detail: None };
        }
    }

    pub fn session(&self) -> Session {
        self.session.lock().map(|s| s.clone()).unwrap_or(Session { gen: 0, outcome: Outcome::Idle, position: None, detail: None })
    }

    pub fn on_reopen(&self, gen: u64, hook: Option<ReopenHook>) {
        if let Ok(mut h) = self.reopen_hook.lock() {
            *h = hook.map(|f| (gen, f));
        }
    }

    fn run_reopen_hook(&self, gen: u64) {
        let hook = self.reopen_hook.lock().ok().and_then(|h| h.as_ref().filter(|(g, _)| *g == gen).map(|(_, f)| f.clone()));
        if let Some(f) = hook {
            f();
        }
    }

    fn set_open(&self, v: bool) {
        if let Ok(mut g) = self.conn.open.lock() {
            *g = v;
            self.conn.cv.notify_all();
        }
    }

    pub fn connected_stream_closed_within(&self, d: Duration) -> bool {
        self.own_closed.lock().ok().and_then(|g| *g).is_some_and(|t| t.elapsed() < d)
    }

    pub fn is_open(&self) -> bool {
        self.conn.open.lock().map(|g| *g).unwrap_or(false)
    }

    fn wait_closed(&self) -> Result<(), String> {
        let g = self.conn.open.lock().map_err(|_| "lock")?;
        let (g, res) = self.conn.cv.wait_timeout_while(g, CLOSE_TIMEOUT, |open| *open).map_err(|_| "lock")?;
        if res.timed_out() && *g {
            return Err("previous stream did not close in time; not opening a second connection".into());
        }
        Ok(())
    }

    fn should_reconnect(&self, reason: i32) -> bool {
        let dropped = reason == END_EOF || reason == END_ERROR;
        let live = self.live_url.lock().map(|u| u.is_some()).unwrap_or(false);
        let was_playing = self.retry.lock().map(|r| r.was_playing).unwrap_or(false);
        dropped && live && was_playing
    }

    fn schedule_reconnect(self: &Arc<Self>, app: &AppHandle, detail: Option<String>) {
        let next = {
            let mut r = match self.retry.lock() {
                Ok(r) => r,
                Err(_) => return,
            };
            if r.attempts >= RECONNECT_WAITS.len() {
                None
            } else {
                r.attempts += 1;
                Some((r.attempts, RECONNECT_WAITS[r.attempts - 1]))
            }
        };
        let Some((attempt, wait)) = next else {
            if let Ok(mut u) = self.live_url.lock() {
                *u = None;
            }
            let detail = Some(format!("gave up after {} attempts{}", RECONNECT_WAITS.len(), detail.map(|d| format!(" · {d}")).unwrap_or_default()));
            self.set_outcome(Outcome::GaveUp, detail.clone());
            let _ = app.emit("player-ended", serde_json::json!({ "reason": 4, "error": -1, "detail": detail }));
            return;
        };
        let gen = self.gen.load(Ordering::SeqCst);
        let Some(url) = self.live_url.lock().ok().and_then(|u| u.clone()) else { return };
        let _ = app.emit("player-reconnecting", serde_json::json!({ "attempt": attempt, "max": RECONNECT_WAITS.len(), "wait": wait, "detail": detail }));
        let me = self.clone();
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(wait));
            if me.gen.load(Ordering::SeqCst) != gen {
                return;
            }
            me.run_reopen_hook(gen);
            if let Err(e) = me.open_if_current(&url, gen) {
                me.set_outcome(Outcome::Failed, Some(e.clone()));
                let _ = app.emit("player-ended", serde_json::json!({ "reason": 4, "error": -1, "detail": e }));
            }
        });
    }

    pub fn load(&self, url: &str, start: Option<f64>) -> Result<u64, String> {
        crate::guard::stream_url(url)?;
        self.load_any(url, start)
    }

    pub fn load_local(&self, path: &std::path::Path) -> Result<(), String> {
        if !path.is_absolute() || !path.is_file() {
            return Err("the file is no longer on disk".into());
        }
        self.load_any(&path.to_string_lossy(), None).map(|_| ())
    }

    fn load_any(&self, target: &str, start: Option<f64>) -> Result<u64, String> {
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut u) = self.live_url.lock() {
            *u = None;
        }
        self.reset_retry();
        self.open_unchecked(target, start, gen)?;
        self.unpause();
        Ok(gen)
    }

    fn unpause(&self) {
        let _ = self.mpv.set("pause", "no");
    }

    pub fn load_live(&self, url: &str) -> Result<u64, String> {
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut u) = self.live_url.lock() {
            *u = Some(url.to_string());
        }
        self.reset_retry();
        self.open_if_current_with(url, None, gen)?;
        self.unpause();
        Ok(gen)
    }

    fn reset_retry(&self) {
        if let Ok(mut r) = self.retry.lock() {
            *r = Retry::default();
        }
    }

    fn open_if_current(&self, url: &str, gen: u64) -> Result<(), String> {
        self.open_if_current_with(url, None, gen)
    }

    fn open_if_current_with(&self, url: &str, start: Option<f64>, gen: u64) -> Result<(), String> {
        crate::guard::stream_url(url)?;
        self.open_unchecked(url, start, gen)
    }

    fn open_unchecked(&self, url: &str, start: Option<f64>, gen: u64) -> Result<(), String> {
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.gen.load(Ordering::SeqCst) != gen {
            return Ok(());
        }
        if self.is_open() {
            self.mpv.command(&["stop"])?;
            self.wait_closed()?;
        }
        self.set_open(true);
        self.begin_session(gen);
        let opts = start.map(|s| format!("start={s}"));
        let r = match &opts {
            Some(o) => self.mpv.command(&["loadfile", url, "replace", "0", o]),
            None => self.mpv.command(&["loadfile", url, "replace"]),
        };
        if let Err(e) = &r {
            self.set_open(false);
            self.set_outcome(Outcome::Failed, Some(e.clone()));
        }
        r
    }

    pub fn stop(&self) -> Result<(), String> {
        self.gen.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut u) = self.live_url.lock() {
            *u = None;
        }
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.is_open() {
            self.mpv.command(&["stop"])?;
            self.wait_closed()?;
        }
        Ok(())
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        self.mpv.command(args)
    }

    pub fn set(&self, k: &str, v: &str) -> Result<(), String> {
        self.mpv.set(k, v)
    }

    pub fn get(&self, k: &str) -> Option<String> {
        self.mpv.get(k)
    }

    pub fn video_rect(&self, x: f64, y: f64, w: f64, h: f64, cw: f64, ch: f64) -> Result<(), String> {
        if cw <= 0.0 || ch <= 0.0 || window::pip_active() {
            return Ok(());
        }
        let r = |v: f64| format!("{:.5}", v.clamp(0.0, 1.0));
        self.mpv.set("video-margin-ratio-left", &r(x / cw))?;
        self.mpv.set("video-margin-ratio-top", &r(y / ch))?;
        self.mpv.set("video-margin-ratio-right", &r((cw - x - w) / cw))?;
        self.mpv.set("video-margin-ratio-bottom", &r((ch - y - h) / ch))?;
        window::set_viewport(cw, ch);
        #[cfg(target_os = "macos")]
        window::keep_video_below(self.parent);
        Ok(())
    }

    pub fn pip_active(&self) -> bool {
        window::pip_active()
    }

    pub fn set_pip(&self, on: bool) -> Result<(), String> {
        let aspect = self.mpv.get("video-params/aspect").and_then(|v| v.parse().ok()).unwrap_or(16.0 / 9.0);
        window::set_pip(self.parent, on, aspect)?;
        if on {
            for side in ["left", "top", "right", "bottom"] {
                self.mpv.set(&format!("video-margin-ratio-{side}"), "0")?;
            }
        }
        self.mpv.command(&["script-message", PIP_MODE_MESSAGE, if on { "on" } else { "off" }])
    }

    #[cfg(target_os = "macos")]
    pub fn keep_video_below(&self) {
        window::keep_video_below(self.parent);
    }

    #[cfg(windows)]
    fn keep_video_below(&self) {
        if let Some(video) = self.mpv.get(WINDOW_ID).and_then(|v| v.parse::<isize>().ok()) {
            window::keep_video_below(video);
        }
    }

    pub fn shutdown(&self) {
        self.running.store(false, Ordering::SeqCst);
        let _ = self.mpv.command(&["stop"]);
        let _ = self.wait_closed();
        self.mpv.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_errors_and_input_warnings_explain_a_stream_problem() {
        assert!(is_stream_problem(LOG_WARN, "ffmpeg"));
        assert!(is_stream_problem(LOG_WARN, "ffmpeg/demuxer"));
        assert!(is_stream_problem(LOG_ERROR, "cplayer"));
        assert!(!is_stream_problem(LOG_WARN, "recorder"));
        assert!(!is_stream_problem(LOG_WARN, "cplayer"));
        assert!(!is_stream_problem(LOG_WARN, "ffmpeg/video"));
        assert!(!is_stream_problem(40, "ffmpeg"));
        assert!(!is_stream_problem(LOG_ERROR, "ffmpeg/video"));
        assert!(!is_stream_problem(LOG_ERROR, "vo/gpu-next"));
        assert!(!is_stream_problem(LOG_ERROR, "recorder"));
        assert!(is_stream_problem(LOG_ERROR, "stream"));
    }
}
