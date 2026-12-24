mod mpv;
mod stream;
mod window;

pub use mpv::Event;
use mpv::Mpv;
use stream::{Next, Stream, END_ERROR, END_REDIRECT, RECONNECT_WAITS};
pub use stream::{Outcome, Session};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const PIP_EXIT_MESSAGE: &str = "altertv-pip-exit";
const PIP_MODE_MESSAGE: &str = "altertv-pip-mode";
#[cfg(target_os = "macos")]
const PIP_SCRIPT: &str = "pip-controls.lua";
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
const RECORDING_CLOSED: &str = "Stopping recording.";
const CACHE_STATE: &str = "demuxer-cache-state";
const SUPERSEDED: &str = "another stream was opened";

const WINDOW_ID: &str = "window-id";
const LOG_ERROR: i32 = 20;
const LOG_WARN: i32 = 30;
const INPUT_MODULES: [&str; 6] = ["ffmpeg", "ffmpeg/demuxer", "lavf", "demux", "stream", "cache"];
const OUTPUT_MODULES: [&str; 7] = ["ffmpeg/video", "ffmpeg/audio", "vd", "ad", "vo", "ao", "recorder"];

fn is_stream_problem(level: i32, module: &str) -> bool {
    let output = OUTPUT_MODULES.iter().any(|m| module == *m || module.strip_prefix(m).is_some_and(|rest| rest.starts_with('/')));
    !output && (level <= LOG_ERROR || (level <= LOG_WARN && INPUT_MODULES.contains(&module)))
}

pub type ReopenHook = Arc<dyn Fn() + Send + Sync>;
pub type Closed = Box<dyn FnOnce() + Send>;

enum Source<'a> {
    Live(&'a str),
    Once { target: &'a str, start: Option<f64>, end: Option<f64> },
}

fn play_range(start: Option<f64>, end: Option<f64>) -> String {
    let options = [("start", start), ("end", end)];
    let set: Vec<String> = options.iter().filter_map(|(k, v)| v.map(|v| format!("{k}={v}"))).collect();
    set.join(",")
}

fn emit_ended(app: &AppHandle, request: Option<u64>, reason: i32, error: i32, detail: Option<String>) {
    let _ = app.emit("player-ended", serde_json::json!({ "request": request, "reason": reason, "error": error, "detail": detail }));
}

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
    stream: Mutex<Stream>,
    log_tail: Mutex<Option<String>>,
    own_closed: Mutex<Option<Instant>>,
    recording_closed: Mutex<Vec<Closed>>,
    reopen_hook: Mutex<Option<(u64, ReopenHook)>>,
}

#[derive(Serialize, Clone)]
pub struct Stats {
    pub request: Option<u64>,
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
const JSON_PROPS: &[&str] = &[CACHE_STATE, "track-list"];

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
            ("title", "AlterTV Video"),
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
            stream: Mutex::new(Stream::idle()),
            log_tail: Mutex::new(None),
            own_closed: Mutex::new(None),
            recording_closed: Mutex::new(Vec::new()),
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
            let request = me.stream().request;
            match &ev {
                Event::Log { level, prefix, text } => {
                    println!("[mpv] [{prefix}] {text}");
                    if text == RECORDING_CLOSED {
                        me.mpv.get(CACHE_STATE);
                        me.run_recording_closed();
                    } else if is_stream_problem(*level, prefix) {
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
                Event::FileLoaded => me.stream().loaded(Instant::now()),
                Event::EndFile { reason, .. } if *reason == END_REDIRECT => {}
                Event::EndFile { reason, error } => {
                    let detail = me.log_tail.lock().ok().and_then(|mut t| t.take());
                    let (next, gen) = {
                        let mut s = me.stream();
                        if s.was_connected() {
                            if let Ok(mut c) = me.own_closed.lock() {
                                *c = Some(Instant::now());
                            }
                        }
                        let gen = s.session.gen;
                        (s.ended(*reason, detail, me.gen.load(Ordering::SeqCst) != gen, Instant::now()), gen)
                    };
                    me.set_open(false);
                    me.run_recording_closed();
                    match next {
                        Next::Ended { detail } => emit_ended(&app, request, *reason, *error, detail),
                        Next::GaveUp { detail } => emit_ended(&app, request, END_ERROR, -1, Some(detail)),
                        Next::Retry { attempt, wait, url, detail } => {
                            let _ = app.emit(
                                "player-reconnecting",
                                serde_json::json!({ "request": request, "attempt": attempt, "max": RECONNECT_WAITS.len(), "wait": wait, "detail": detail }),
                            );
                            me.reconnect_after(&app, Duration::from_secs(wait), url, gen);
                        }
                    }
                }
                Event::VideoReconfig => me.keep_video_below(),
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
                let _ = app.emit("player-event", serde_json::json!({ "request": request, "name": name }));
            }
            if ev == Event::Shutdown || !me.running.load(Ordering::SeqCst) {
                me.set_open(false);
                me.run_recording_closed();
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
                let gen = me.stream().session.gen;
                if let Some(pos) = me.mpv.get("time-pos").and_then(|v| v.parse::<f64>().ok()) {
                    let mut s = me.stream();
                    if s.session.gen == gen {
                        s.session.position = Some(pos);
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
                let request = me.stream().request;
                let _ = app.emit("player-stats", Stats { request, props });
            }
        });
    }

    fn stream(&self) -> MutexGuard<'_, Stream> {
        self.stream.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn request(&self) -> Option<u64> {
        self.stream().request
    }

    pub fn session(&self) -> Session {
        self.stream().session.clone()
    }

    pub fn record_to(&self, gen: u64, path: &std::path::Path) -> Result<(), String> {
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.gen.load(Ordering::SeqCst) != gen {
            return Err(SUPERSEDED.into());
        }
        self.mpv.set("stream-record", &path.to_string_lossy())
    }

    pub fn stop_recording(&self) -> Result<(), String> {
        self.mpv.set("stream-record", "")
    }

    pub fn finish_recording(&self, then: Closed) -> Result<(), String> {
        self.recording_closed.lock().map_err(|_| "lock")?.push(then);
        let r = self.stop_recording();
        if !self.is_open() {
            self.run_recording_closed();
        }
        r
    }

    fn run_recording_closed(&self) {
        let waiting = self.recording_closed.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
        for f in waiting {
            f();
        }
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

    fn reconnect_after(self: &Arc<Self>, app: &AppHandle, wait: Duration, url: String, gen: u64) {
        let me = self.clone();
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            if me.gen.load(Ordering::SeqCst) != gen {
                return;
            }
            me.run_reopen_hook(gen);
            if let Err(e) = me.reopen(&url, gen) {
                let request = me.stream().request;
                emit_ended(&app, request, END_ERROR, -1, Some(e));
            }
        });
    }

    pub fn load(&self, url: &str, start: Option<f64>, end: Option<f64>, request: Option<u64>) -> Result<u64, String> {
        crate::guard::stream_url(url)?;
        self.open(Source::Once { target: url, start, end }, request)
    }

    pub fn load_local(&self, path: &std::path::Path, request: Option<u64>) -> Result<(), String> {
        if !path.is_absolute() || !path.is_file() {
            return Err("the file is no longer on disk".into());
        }
        self.open(Source::Once { target: &path.to_string_lossy(), start: None, end: None }, request).map(|_| ())
    }

    pub fn load_live(&self, url: &str, request: Option<u64>) -> Result<u64, String> {
        crate::guard::stream_url(url)?;
        self.open(Source::Live(url), request)
    }

    fn open(&self, source: Source, request: Option<u64>) -> Result<u64, String> {
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.gen.load(Ordering::SeqCst) != gen {
            return Err(SUPERSEDED.into());
        }
        self.close_current()?;
        self.stop_recording()?;
        let (target, options, live_url) = match source {
            Source::Live(url) => (url, String::new(), Some(url.to_string())),
            Source::Once { target, start, end } => (target, play_range(start, end), None),
        };
        self.stream().open(gen, request, live_url);
        self.loadfile(target, &options)?;
        self.mpv.set("pause", "no")?;
        Ok(gen)
    }

    fn reopen(&self, url: &str, gen: u64) -> Result<(), String> {
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.gen.load(Ordering::SeqCst) != gen {
            return Ok(());
        }
        self.stream().reopen();
        self.loadfile(url, "")
    }

    fn close_current(&self) -> Result<(), String> {
        if self.is_open() {
            self.mpv.command(&["stop"])?;
            self.wait_closed()?;
        }
        Ok(())
    }

    fn loadfile(&self, target: &str, options: &str) -> Result<(), String> {
        self.set_open(true);
        let r = if options.is_empty() {
            self.mpv.command(&["loadfile", target, "replace"])
        } else {
            self.mpv.command(&["loadfile", target, "replace", "0", options])
        };
        if let Err(e) = &r {
            self.stream().fail(e.clone());
            self.set_open(false);
        }
        r
    }

    pub fn stop(&self) -> Result<(), String> {
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.close_after_stop()
    }

    pub fn current(&self) -> u64 {
        self.gen.load(Ordering::SeqCst)
    }

    pub fn stop_if_current(&self, gen: u64) -> Result<bool, String> {
        if self.gen.compare_exchange(gen, gen + 1, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Ok(false);
        }
        self.close_after_stop().map(|()| true)
    }

    fn close_after_stop(&self) -> Result<(), String> {
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        self.stream().stop_waiting();
        self.close_current()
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
        window::attach(self.parent);
        Ok(())
    }

    pub fn pip_active(&self) -> bool {
        window::pip_active()
    }

    pub fn set_pip(&self, on: bool) -> Result<(), String> {
        let aspect = self.mpv.get("video-params/aspect").and_then(|v| v.parse().ok()).unwrap_or(16.0 / 9.0);
        window::set_pip(self.parent, on, aspect)?;
        let r = self.show_pip_controls(on);
        if on && r.is_err() {
            window::set_pip(self.parent, false, aspect)?;
        }
        r
    }

    fn show_pip_controls(&self, on: bool) -> Result<(), String> {
        if on {
            for side in ["left", "top", "right", "bottom"] {
                self.mpv.set(&format!("video-margin-ratio-{side}"), "0")?;
            }
        }
        self.mpv.command(&["script-message", PIP_MODE_MESSAGE, if on { "on" } else { "off" }])
    }

    #[cfg(target_os = "macos")]
    pub fn follow_parent(&self) {
        window::attach(self.parent);
    }

    fn keep_video_below(&self) {
        let Some(id) = self.mpv.get(WINDOW_ID) else { return };
        let r = id.parse::<isize>().map_err(|e| format!("unexpected window id {id}: {e}")).and_then(|video| window::keep_video_below(self.parent, video));
        if let Err(e) = r {
            eprintln!("[player] the video could not be placed behind the page: {e}");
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

    #[cfg(windows)]
    fn silent_mpv() -> Mpv {
        let m = Mpv::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/libmpv-2.dll")).unwrap();
        for (k, v) in [("vo", "null"), ("ao", "null"), ("idle", "yes"), ("terminal", "no")] {
            m.set_option(k, v).unwrap();
        }
        m.init("warn").unwrap();
        m
    }

    #[cfg(windows)]
    fn wait_for(m: &Mpv, what: &str, wanted: impl Fn(&Event) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !wanted(&m.wait_event(0.2)) {
            assert!(Instant::now() < deadline, "no {what}");
        }
    }

    #[cfg(windows)]
    fn fixture(name: &str) -> String {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name).to_string_lossy().into_owned()
    }

    #[cfg(windows)]
    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("altertv-mpv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    fn assert_closed(p: &std::path::Path) {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn mpv_overwrites_the_record_file_so_each_stream_needs_its_own_part() {
        let dir = temp("parts");
        let (one, two) = (dir.join("rec.ts"), dir.join("rec (part 2).ts"));
        let m = silent_mpv();
        let play = |part: &std::path::Path, file: &str| {
            m.set("stream-record", &part.to_string_lossy()).unwrap();
            m.command(&["loadfile", &fixture(file), "replace"]).unwrap();
            wait_for(&m, "end of the file", |e| matches!(e, Event::EndFile { .. }));
            assert_closed(part);
            std::fs::read(part).unwrap()
        };
        let first = play(&one, "a.ts");
        let second = play(&two, "b.ts");
        assert!(!first.is_empty() && !second.is_empty());
        assert_eq!(std::fs::read(&one).unwrap(), first);
        assert_ne!(play(&one, "b.ts"), first);
        m.destroy();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn mpv_plays_and_seeks_across_joined_parts() {
        let dir = temp("joined");
        let parts = ["a.ts", "b.ts"].map(|f| {
            let m = silent_mpv();
            let part = dir.join(f);
            m.set("stream-record", &part.to_string_lossy()).unwrap();
            m.command(&["loadfile", &fixture(f), "replace"]).unwrap();
            wait_for(&m, "end of the file", |e| matches!(e, Event::EndFile { .. }));
            m.destroy();
            part
        });
        let joined = dir.join("joined.ts");
        crate::ts::join(&parts, &joined).unwrap();
        let m = silent_mpv();
        let number = |k: &str| m.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap();
        m.set("pause", "yes").unwrap();
        m.command(&["loadfile", &joined.to_string_lossy(), "replace"]).unwrap();
        wait_for(&m, "start", |e| matches!(e, Event::PlaybackRestart));
        assert!((number("duration") - 4.0).abs() < 0.2, "{}", number("duration"));
        let keyframe_interval = 1.0;
        for at in [2.5, 0.5] {
            m.command(&["seek", &at.to_string(), "absolute+exact"]).unwrap();
            wait_for(&m, "seek", |e| matches!(e, Event::PlaybackRestart));
            let late = number("time-pos") - at;
            assert!((0.0..=keyframe_interval).contains(&late), "a seek to {at} landed {late} s later");
        }
        m.destroy();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn mpv_ends_a_stream_at_the_end_of_the_show() {
        let m = silent_mpv();
        let options = play_range(None, Some(1.0));
        m.command(&["loadfile", &fixture("a.ts"), "replace", "0", &options]).unwrap();
        let mut last = 0.0;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(at) = m.get("time-pos").and_then(|v| v.parse::<f64>().ok()) {
                last = at;
            }
            if let Event::EndFile { reason, .. } = m.wait_event(0.02) {
                assert_eq!(reason, stream::END_EOF);
                break;
            }
            assert!(Instant::now() < deadline, "the stream did not end");
        }
        assert!((0.8..=1.0).contains(&last), "{last}");
        m.destroy();
        assert_eq!(play_range(None, None), "");
        assert_eq!(play_range(Some(12.5), Some(3000.0)), "start=12.5,end=3000");
    }

    #[cfg(windows)]
    #[test]
    fn mpv_says_when_it_closes_the_record_file_during_a_stream() {
        let dir = temp("closed");
        let file = dir.join("rec.ts");
        let m = silent_mpv();
        m.set("loop-file", "inf").unwrap();
        m.set("stream-record", &file.to_string_lossy()).unwrap();
        m.command(&["loadfile", &fixture("a.ts"), "replace"]).unwrap();
        wait_for(&m, "record file", |_| file.is_file());
        m.set("stream-record", "").unwrap();
        wait_for(&m, "closing message", |e| matches!(e, Event::Log { text, .. } if text == RECORDING_CLOSED));
        m.get(CACHE_STATE);
        assert_closed(&file);
        m.destroy();
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
