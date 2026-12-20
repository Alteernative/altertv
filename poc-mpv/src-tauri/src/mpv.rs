use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_void, CStr, CString};

#[repr(C)]
pub struct Event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}
#[repr(C)]
pub struct LogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

type Handle = *mut c_void;

pub struct Mpv {
    _lib: Library,
    h: Handle,
    set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    wait_event: unsafe extern "C" fn(Handle, f64) -> *mut Event,
    request_log_messages: unsafe extern "C" fn(Handle, *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    initialize: unsafe extern "C" fn(Handle) -> c_int,
}
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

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
            let h = create();
            if h.is_null() {
                return Err("mpv_create returned null".into());
            }
            Ok(Mpv {
                h,
                set_option_string: sym!(b"mpv_set_option_string\0"),
                command: sym!(b"mpv_command\0"),
                set_property_string: sym!(b"mpv_set_property_string\0"),
                get_property_string: sym!(b"mpv_get_property_string\0"),
                free: sym!(b"mpv_free\0"),
                wait_event: sym!(b"mpv_wait_event\0"),
                request_log_messages: sym!(b"mpv_request_log_messages\0"),
                error_string: sym!(b"mpv_error_string\0"),
                initialize: sym!(b"mpv_initialize\0"),
                _lib: lib,
            })
        }
    }
    fn check(&self, rc: c_int, what: &str) -> Result<(), String> {
        if rc >= 0 {
            return Ok(());
        }
        let msg = unsafe { CStr::from_ptr((self.error_string)(rc)) }.to_string_lossy();
        Err(format!("{what}: {msg} ({rc})"))
    }
    pub fn set_option(&self, k: &str, v: &str) -> Result<(), String> {
        let rc = unsafe { (self.set_option_string)(self.h, cs(k).as_ptr(), cs(v).as_ptr()) };
        self.check(rc, &format!("option {k}={v}"))
    }
    pub fn init(&self) -> Result<(), String> {
        let rc = unsafe { (self.initialize)(self.h) };
        self.check(rc, "mpv_initialize")?;
        unsafe { (self.request_log_messages)(self.h, cs("info").as_ptr()) };
        Ok(())
    }
    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| cs(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.command)(self.h, ptrs.as_ptr()) };
        self.check(rc, &format!("command {:?}", args))
    }
    pub fn set(&self, k: &str, v: &str) -> Result<(), String> {
        let rc = unsafe { (self.set_property_string)(self.h, cs(k).as_ptr(), cs(v).as_ptr()) };
        self.check(rc, &format!("set {k}={v}"))
    }
    pub fn get(&self, k: &str) -> Option<String> {
        unsafe {
            let p = (self.get_property_string)(self.h, cs(k).as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.free)(p as *mut c_void);
            Some(s)
        }
    }
    pub fn wait_event(&self, timeout: f64) -> (i32, Option<String>) {
        unsafe {
            let ev = &*(self.wait_event)(self.h, timeout);
            let log = if ev.event_id == 2 && !ev.data.is_null() {
                let m = &*(ev.data as *const LogMessage);
                Some(format!(
                    "[{}] {}",
                    CStr::from_ptr(m.prefix).to_string_lossy(),
                    CStr::from_ptr(m.text).to_string_lossy().trim_end()
                ))
            } else {
                None
            };
            (ev.event_id, log)
        }
    }
}

pub fn event_name(id: i32) -> &'static str {
    match id {
        1 => "shutdown",
        6 => "start-file",
        7 => "end-file",
        8 => "file-loaded",
        17 => "video-reconfig",
        18 => "audio-reconfig",
        20 => "seek",
        21 => "playback-restart",
        _ => "",
    }
}
