mod mpv;
mod window;

pub use mpv::Event;
use mpv::Mpv;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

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
        let wid = (parent as usize as u32).to_string();
        let read_ahead = format!("{}MiB", cfg.read_ahead_mib);
        let options: Vec<(&str, &str)> = vec![
            ("wid", &wid),
            ("vo", "gpu-next"),
            ("gpu-context", "d3d11"),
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
            ("alang", "fre,fra,fr,eng,en"),
            ("slang", ""),
        ];
        for (k, v) in options {
            m.set_option(k, v)?;
        }
        m.init("info")?;

        let p = Arc::new(Player {
            mpv: m,
            conn: Arc::new(Connection { open: Mutex::new(false), cv: Condvar::new() }),
            load_lock: Mutex::new(()),
            running: Arc::new(AtomicBool::new(true)),
            parent,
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
                Event::Log(l) => println!("[mpv] {l}"),
                Event::StartFile => me.set_open(true),
                Event::EndFile { reason, error } => {
                    me.set_open(false);
                    let _ = app.emit("player-ended", serde_json::json!({ "reason": reason, "error": error }));
                }
                Event::VideoReconfig => window::keep_video_below(me.parent),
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
                let mut props = serde_json::Map::new();
                for k in STRING_PROPS {
                    if let Some(v) = me.mpv.get(k) {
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

    fn set_open(&self, v: bool) {
        if let Ok(mut g) = self.conn.open.lock() {
            *g = v;
            self.conn.cv.notify_all();
        }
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

    pub fn load(&self, url: &str, start: Option<f64>) -> Result<(), String> {
        let _guard = self.load_lock.lock().map_err(|_| "lock")?;
        if self.is_open() {
            self.mpv.command(&["stop"])?;
            self.wait_closed()?;
        }
        self.set_open(true);
        let opts = start.map(|s| format!("start={s}"));
        let r = match &opts {
            Some(o) => self.mpv.command(&["loadfile", url, "replace", "0", o]),
            None => self.mpv.command(&["loadfile", url, "replace"]),
        };
        if r.is_err() {
            self.set_open(false);
        }
        r
    }

    pub fn stop(&self) -> Result<(), String> {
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
        if cw <= 0.0 || ch <= 0.0 {
            return Ok(());
        }
        let r = |v: f64| format!("{:.5}", v.clamp(0.0, 1.0));
        self.mpv.set("video-margin-ratio-left", &r(x / cw))?;
        self.mpv.set("video-margin-ratio-top", &r(y / ch))?;
        self.mpv.set("video-margin-ratio-right", &r((cw - x - w) / cw))?;
        self.mpv.set("video-margin-ratio-bottom", &r((ch - y - h) / ch))?;
        window::keep_video_below(self.parent);
        Ok(())
    }

    pub fn shutdown(&self) {
        self.running.store(false, Ordering::SeqCst);
        let _ = self.mpv.command(&["stop"]);
        let _ = self.wait_closed();
        self.mpv.destroy();
    }
}
