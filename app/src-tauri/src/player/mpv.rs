use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::RwLock;

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct RawEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct RawClientMessage {
    num_args: c_int,
    args: *const *const c_char,
}

#[repr(C)]
struct RawProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    None,
    Shutdown,
    Log { level: i32, prefix: String, text: String },
    StartFile,
    EndFile { reason: i32, error: i32 },
    FileLoaded,
    VideoReconfig,
    AudioReconfig,
    Seek,
    PlaybackRestart,
    ClientMessage(Vec<String>),
    PropertyChange(String),
    Other(i32),
}

impl Event {
    pub fn name(&self) -> Option<&'static str> {
        Some(match self {
            Event::Shutdown => "shutdown",
            Event::StartFile => "start-file",
            Event::EndFile { .. } => "end-file",
            Event::FileLoaded => "file-loaded",
            Event::VideoReconfig => "video-reconfig",
            Event::AudioReconfig => "audio-reconfig",
            Event::Seek => "seek",
            Event::PlaybackRestart => "playback-restart",
            _ => return None,
        })
    }
}

const EV_NONE: c_int = 0;
const EV_SHUTDOWN: c_int = 1;
const EV_LOG_MESSAGE: c_int = 2;
const EV_START_FILE: c_int = 6;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const EV_CLIENT_MESSAGE: c_int = 16;
const EV_VIDEO_RECONFIG: c_int = 17;
const EV_AUDIO_RECONFIG: c_int = 18;
const EV_SEEK: c_int = 20;
const EV_PLAYBACK_RESTART: c_int = 21;
const EV_PROPERTY_CHANGE: c_int = 22;
const FORMAT_NONE: c_int = 0;

type Handle = *mut c_void;

struct Api {
    _lib: Library,
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut RawEvent,
    wakeup: unsafe extern "C" fn(Handle),
    request_log_messages: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
    terminate_destroy: unsafe extern "C" fn(Handle),
}

struct Ptr(Handle);
unsafe impl Send for Ptr {}
unsafe impl Sync for Ptr {}

pub struct Mpv {
    api: Api,
    h: RwLock<Option<Ptr>>,
}

fn cs(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| format!("{:?} contains a NUL byte", s.chars().take(40).collect::<String>()))
}

impl Mpv {
    pub fn load(dll: &std::path::Path) -> Result<Self, String> {
        unsafe {
            let lib = Library::new(dll).map_err(|e| format!("load {}: {e}", dll.display()))?;
            macro_rules! sym {
                ($n:literal) => {{
                    let s: Symbol<_> = lib.get($n).map_err(|e| format!("{}: {e}", stringify!($n)))?;
                    *s
                }};
            }
            let create: unsafe extern "C" fn() -> Handle = sym!(b"mpv_create\0");
            let api = Api {
                set_option_string: sym!(b"mpv_set_option_string\0"),
                command: sym!(b"mpv_command\0"),
                set_property_string: sym!(b"mpv_set_property_string\0"),
                get_property_string: sym!(b"mpv_get_property_string\0"),
                free: sym!(b"mpv_free\0"),
                wait_event: sym!(b"mpv_wait_event\0"),
                wakeup: sym!(b"mpv_wakeup\0"),
                request_log_messages: sym!(b"mpv_request_log_messages\0"),
                observe_property: sym!(b"mpv_observe_property\0"),
                error_string: sym!(b"mpv_error_string\0"),
                initialize: sym!(b"mpv_initialize\0"),
                terminate_destroy: sym!(b"mpv_terminate_destroy\0"),
                _lib: lib,
            };
            let h = create();
            if h.is_null() {
                return Err("mpv_create returned null".into());
            }
            Ok(Mpv { api, h: RwLock::new(Some(Ptr(h))) })
        }
    }

    fn with<T>(&self, f: impl FnOnce(Handle) -> T) -> Result<T, String> {
        let g = self.h.read().map_err(|_| "mpv lock poisoned".to_string())?;
        match g.as_ref() {
            Some(p) => Ok(f(p.0)),
            None => Err("mpv destroyed".into()),
        }
    }

    fn check(&self, rc: c_int, what: &str) -> Result<(), String> {
        if rc >= 0 {
            return Ok(());
        }
        let msg = unsafe { CStr::from_ptr((self.api.error_string)(rc)) }.to_string_lossy();
        Err(format!("{what}: {msg} ({rc})"))
    }

    pub fn set_option(&self, k: &str, v: &str) -> Result<(), String> {
        let (ck, cv) = (cs(k)?, cs(v)?);
        let rc = self.with(|h| unsafe { (self.api.set_option_string)(h, ck.as_ptr(), cv.as_ptr()) })?;
        self.check(rc, &format!("option {k}={v}"))
    }

    pub fn init(&self, log_level: &str) -> Result<(), String> {
        let rc = self.with(|h| unsafe { (self.api.initialize)(h) })?;
        self.check(rc, "mpv_initialize")?;
        let level = cs(log_level)?;
        self.with(|h| unsafe { (self.api.request_log_messages)(h, level.as_ptr()) })?;
        Ok(())
    }

    pub fn observe(&self, name: &str) -> Result<(), String> {
        let cn = cs(name)?;
        let rc = self.with(|h| unsafe { (self.api.observe_property)(h, 0, cn.as_ptr(), FORMAT_NONE) })?;
        self.check(rc, &format!("observe {name}"))
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cs(a)).collect::<Result<_, _>>()?;
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = self.with(|h| unsafe { (self.api.command)(h, ptrs.as_ptr()) })?;
        self.check(rc, &format!("command {:?}", args.first().unwrap_or(&"")))
    }

    pub fn set(&self, k: &str, v: &str) -> Result<(), String> {
        let (ck, cv) = (cs(k)?, cs(v)?);
        let rc = self.with(|h| unsafe { (self.api.set_property_string)(h, ck.as_ptr(), cv.as_ptr()) })?;
        self.check(rc, &format!("set {k}"))
    }

    pub fn get(&self, k: &str) -> Option<String> {
        let ck = cs(k).ok()?;
        self.with(|h| unsafe {
            let p = (self.api.get_property_string)(h, ck.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.api.free)(p as *mut c_void);
            Some(s)
        })
        .ok()
        .flatten()
    }

    pub fn wait_event(&self, timeout: f64) -> Event {
        self.with(|h| unsafe {
            let ev = &*(self.api.wait_event)(h, timeout);
            match ev.event_id {
                EV_NONE => Event::None,
                EV_SHUTDOWN => Event::Shutdown,
                EV_LOG_MESSAGE if !ev.data.is_null() => {
                    let m = &*(ev.data as *const RawLogMessage);
                    Event::Log {
                        level: m.log_level,
                        prefix: CStr::from_ptr(m.prefix).to_string_lossy().into_owned(),
                        text: crate::redact::redact(CStr::from_ptr(m.text).to_string_lossy().trim_end()),
                    }
                }
                EV_START_FILE => Event::StartFile,
                EV_END_FILE => {
                    let (reason, error) = if ev.data.is_null() {
                        (0, 0)
                    } else {
                        let e = &*(ev.data as *const RawEndFile);
                        (e.reason, e.error)
                    };
                    Event::EndFile { reason, error }
                }
                EV_FILE_LOADED => Event::FileLoaded,
                EV_CLIENT_MESSAGE if !ev.data.is_null() => {
                    let m = &*(ev.data as *const RawClientMessage);
                    let args = (0..m.num_args.max(0) as usize)
                        .map(|i| CStr::from_ptr(*m.args.add(i)).to_string_lossy().into_owned())
                        .collect();
                    Event::ClientMessage(args)
                }
                EV_VIDEO_RECONFIG => Event::VideoReconfig,
                EV_AUDIO_RECONFIG => Event::AudioReconfig,
                EV_SEEK => Event::Seek,
                EV_PLAYBACK_RESTART => Event::PlaybackRestart,
                EV_PROPERTY_CHANGE if !ev.data.is_null() => {
                    let p = &*(ev.data as *const RawProperty);
                    Event::PropertyChange(CStr::from_ptr(p.name).to_string_lossy().into_owned())
                }
                other => Event::Other(other),
            }
        })
        .unwrap_or(Event::Shutdown)
    }

    pub fn destroy(&self) {
        let _ = self.with(|h| unsafe { (self.api.wakeup)(h) });
        if let Ok(mut g) = self.h.write() {
            if let Some(p) = g.take() {
                unsafe { (self.api.terminate_destroy)(p.0) };
            }
        }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play_to_end(m: &Mpv, file: &str) {
        m.command(&["loadfile", file, "replace"]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < deadline {
            if let Event::EndFile { .. } = m.wait_event(1.0) {
                return;
            }
        }
        panic!("{file} did not finish");
    }

    #[test]
    #[ignore]
    fn switching_the_record_file_before_the_next_stream_keeps_the_previous_part() {
        let dir = std::path::PathBuf::from(std::env::var("MPV_TEST_DIR").expect("MPV_TEST_DIR with a.ts and b.ts"));
        let m = Mpv::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor/libmpv-2.dll")).unwrap();
        for (k, v) in [("vo", "null"), ("ao", "null"), ("idle", "yes"), ("terminal", "no")] {
            m.set_option(k, v).unwrap();
        }
        m.init("warn").unwrap();
        let (one, two) = (dir.join("rec.ts"), dir.join("rec (part 2).ts"));
        m.set("stream-record", &one.to_string_lossy()).unwrap();
        play_to_end(&m, &dir.join("a.ts").to_string_lossy());
        let first = std::fs::metadata(&one).unwrap().len();
        m.set("stream-record", &two.to_string_lossy()).unwrap();
        play_to_end(&m, &dir.join("b.ts").to_string_lossy());
        m.set("stream-record", "").unwrap();
        assert!(first > 10_000, "part 1 has {first} bytes");
        assert_eq!(std::fs::metadata(&one).unwrap().len(), first, "part 1 was changed by the next stream");
        assert!(std::fs::metadata(&two).unwrap().len() > 10_000);
        m.set("stream-record", &one.to_string_lossy()).unwrap();
        play_to_end(&m, &dir.join("b.ts").to_string_lossy());
        m.set("stream-record", "").unwrap();
        assert_ne!(std::fs::metadata(&one).unwrap().len(), first, "reusing the same record file overwrites it");
        m.destroy();
    }
}
