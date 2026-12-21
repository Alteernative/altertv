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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    None,
    Shutdown,
    Log(String),
    StartFile,
    EndFile { reason: i32, error: i32 },
    FileLoaded,
    VideoReconfig,
    AudioReconfig,
    Seek,
    PlaybackRestart,
    ClientMessage(Vec<String>),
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

fn cs(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

impl Mpv {
    pub fn load(dll: &std::path::Path) -> Result<Self, String> {
        unsafe {
            let lib = Library::new(dll).map_err(|e| format!("load {}: {e}", dll.display()))?;
            macro_rules! sym {
                ($n:literal) => {{
                    let s: Symbol<*const c_void> = lib.get($n).map_err(|e| format!("{}: {e}", stringify!($n)))?;
                    std::mem::transmute(*s)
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
        let rc = self.with(|h| unsafe { (self.api.set_option_string)(h, cs(k).as_ptr(), cs(v).as_ptr()) })?;
        self.check(rc, &format!("option {k}={v}"))
    }

    pub fn init(&self, log_level: &str) -> Result<(), String> {
        let rc = self.with(|h| unsafe { (self.api.initialize)(h) })?;
        self.check(rc, "mpv_initialize")?;
        self.with(|h| unsafe { (self.api.request_log_messages)(h, cs(log_level).as_ptr()) })?;
        Ok(())
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cs(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = self.with(|h| unsafe { (self.api.command)(h, ptrs.as_ptr()) })?;
        self.check(rc, &format!("command {:?}", args.first().unwrap_or(&"")))
    }

    pub fn set(&self, k: &str, v: &str) -> Result<(), String> {
        let rc = self.with(|h| unsafe { (self.api.set_property_string)(h, cs(k).as_ptr(), cs(v).as_ptr()) })?;
        self.check(rc, &format!("set {k}"))
    }

    pub fn get(&self, k: &str) -> Option<String> {
        self.with(|h| unsafe {
            let p = (self.api.get_property_string)(h, cs(k).as_ptr());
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
                    // mpv prints the URLs it opens; mask the login in them.
                    Event::Log(crate::redact::redact(&format!(
                        "[{}] {}",
                        CStr::from_ptr(m.prefix).to_string_lossy(),
                        CStr::from_ptr(m.text).to_string_lossy().trim_end()
                    )))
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
