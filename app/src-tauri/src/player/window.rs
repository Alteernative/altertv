#[cfg(windows)]
use std::time::Duration;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, SetWindowPos, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

#[cfg(windows)]
const MPV_WINDOW_CLASS: &str = "mpv";

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn push_bottom(parent: isize) -> bool {
    let class = wide(MPV_WINDOW_CLASS);
    unsafe {
        let h = FindWindowExW(parent as HWND, std::ptr::null_mut(), class.as_ptr(), std::ptr::null());
        if h.is_null() {
            return false;
        }
        SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        true
    }
}

#[cfg(windows)]
pub fn keep_video_below(parent: isize) {
    if push_bottom(parent) {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            if push_bottom(parent) {
                return;
            }
        }
        eprintln!("[player] mpv video window (class \"{MPV_WINDOW_CLASS}\") not found; video may cover the UI");
    });
}

#[cfg(target_os = "macos")]
pub const MPV_WINDOW_TITLE: &str = "AlterTV Video";

#[cfg(target_os = "macos")]
mod mac {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSRect;
    use std::ffi::{c_char, c_void, CStr};

    const NS_WINDOW_BELOW: isize = -1;
    const FULL_SCREEN_PRIMARY: usize = 1 << 7;
    const FULL_SCREEN_NONE: usize = 1 << 9;

    extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *const c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    }

    pub fn on_main<F: FnOnce() + Send + 'static>(f: F) {
        extern "C" fn run<F: FnOnce()>(ctx: *mut c_void) {
            let f = unsafe { Box::from_raw(ctx as *mut F) };
            f();
        }
        let ctx = Box::into_raw(Box::new(f)) as *mut c_void;
        unsafe { dispatch_async_f(std::ptr::addr_of!(_dispatch_main_q), ctx, run::<F>) };
    }

    unsafe fn has_title(w: *mut AnyObject, want: &str) -> bool {
        let t: *mut AnyObject = msg_send![w, title];
        if t.is_null() {
            return false;
        }
        let s: *const c_char = msg_send![t, UTF8String];
        !s.is_null() && CStr::from_ptr(s).to_bytes() == want.as_bytes()
    }

    pub fn attach(view: isize) -> bool {
        unsafe {
            let view = view as *mut AnyObject;
            let parent: *mut AnyObject = msg_send![view, window];
            if parent.is_null() {
                return false;
            }
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let windows: *mut AnyObject = msg_send![app, windows];
            let n: usize = msg_send![windows, count];
            let mut video: *mut AnyObject = std::ptr::null_mut();
            for i in 0..n {
                let w: *mut AnyObject = msg_send![windows, objectAtIndex: i];
                if w != parent && has_title(w, super::MPV_WINDOW_TITLE) {
                    video = w;
                    break;
                }
            }
            if video.is_null() {
                return false;
            }
            let current: *mut AnyObject = msg_send![video, parentWindow];
            if current != parent {
                let _: () = msg_send![video, setIgnoresMouseEvents: true];
                let _: () = msg_send![video, setHasShadow: false];
                let _: () = msg_send![parent, setIgnoresMouseEvents: false];
                let behavior: usize = msg_send![parent, collectionBehavior];
                let behavior = (behavior & !FULL_SCREEN_PRIMARY) | FULL_SCREEN_NONE;
                let _: () = msg_send![parent, setCollectionBehavior: behavior];
                let _: () = msg_send![parent, addChildWindow: video, ordered: NS_WINDOW_BELOW];
            }
            let parent_number: isize = msg_send![parent, windowNumber];
            let _: () = msg_send![video, orderWindow: NS_WINDOW_BELOW, relativeTo: parent_number];
            let frame: NSRect = msg_send![parent, frame];
            let content: NSRect = msg_send![parent, contentRectForFrameRect: frame];
            let _: () = msg_send![video, setFrame: content, display: true];
            true
        }
    }
}

#[cfg(target_os = "macos")]
fn attach_with_retry(parent: isize, tries_left: u32) {
    mac::on_main(move || {
        if mac::attach(parent) {
            return;
        }
        if tries_left == 0 {
            eprintln!("[player] mpv video window not found; video may show in its own window");
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            attach_with_retry(parent, tries_left - 1);
        });
    });
}

#[cfg(target_os = "macos")]
pub fn keep_video_below(parent: isize) {
    attach_with_retry(parent, 40);
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn keep_video_below(_parent: isize) {}
