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
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::ffi::{c_char, c_void, CStr};

    const NS_WINDOW_BELOW: isize = -1;
    const FULL_SCREEN_PRIMARY: usize = 1 << 7;
    const FULL_SCREEN_NONE: usize = 1 << 9;
    const JOIN_ALL_SPACES: usize = 1 << 0;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    const STYLE_RESIZABLE: usize = 1 << 3;
    const FLOATING_LEVEL: isize = 3;
    const PIP_WIDTH: f64 = 480.0;
    const PIP_MARGIN: f64 = 20.0;

    pub static PIP: AtomicBool = AtomicBool::new(false);
    static SAVED: Mutex<Option<(usize, usize, isize)>> = Mutex::new(None);

    /// Height of the page's visible area, in points, as the interface last reported it
    /// (`video_rect`). The web view runs under the title bar, but the page starts below it.
    pub static VIEWPORT_H: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    // mpv's video window (its `Window` class, video/out/mac/window.swift) is made for a
    // standalone player: it makes itself the app's main window, accepts keyboard focus,
    // and keeps its frame below the menu bar and the notch (`constrainFrameRect`). Behind
    // the AlterTV window that means Escape and other keys go to mpv instead of the
    // interface, and in full screen the video sits 38 pt lower than the interface. While
    // attached (not in picture in picture) the window therefore refuses focus and takes
    // the frame it is given; in picture in picture mpv's own behaviour applies.
    static ORIGINAL_CONSTRAIN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static PATCHED: std::sync::Once = std::sync::Once::new();

    #[link(name = "objc")]
    extern "C" {
        fn object_getClass(obj: *const AnyObject) -> *const c_void;
        fn class_getName(cls: *const c_void) -> *const c_char;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn class_replaceMethod(cls: *const c_void, sel: *const c_void, imp: *const c_void, types: *const c_char) -> *const c_void;
    }

    type ConstrainFn = extern "C" fn(*mut AnyObject, *const c_void, NSRect, *mut AnyObject) -> NSRect;

    extern "C" fn constrain(this: *mut AnyObject, cmd: *const c_void, rect: NSRect, screen: *mut AnyObject) -> NSRect {
        let orig = ORIGINAL_CONSTRAIN.load(Ordering::SeqCst);
        if PIP.load(Ordering::SeqCst) && orig != 0 {
            let f: ConstrainFn = unsafe { std::mem::transmute(orig) };
            return f(this, cmd, rect, screen);
        }
        rect
    }

    extern "C" fn can_become_key(_this: *mut AnyObject, _cmd: *const c_void) -> bool {
        PIP.load(Ordering::SeqCst)
    }

    unsafe fn patch_video_class(video: *mut AnyObject) {
        PATCHED.call_once(|| {
            let cls = object_getClass(video);
            let name = CStr::from_ptr(class_getName(cls)).to_string_lossy();
            // Only ever patch mpv's own subclass, never NSWindow itself.
            if cls.is_null() || name == "NSWindow" || name == "NSPanel" {
                eprintln!("[player] mpv video window has class {name}; not patching it");
                return;
            }
            let rect = "{CGRect={CGPoint=dd}{CGSize=dd}}";
            let types = std::ffi::CString::new(format!("{rect}@:{rect}@")).unwrap();
            let sel = sel_registerName(c"constrainFrameRect:toScreen:".as_ptr());
            let orig = class_replaceMethod(cls, sel, constrain as *const c_void, types.as_ptr());
            ORIGINAL_CONSTRAIN.store(orig as usize, Ordering::SeqCst);
            for s in [c"canBecomeKeyWindow", c"canBecomeMainWindow"] {
                class_replaceMethod(cls, sel_registerName(s.as_ptr()), can_become_key as *const c_void, c"B@:".as_ptr());
            }
        });
    }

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

    unsafe fn windows_of(view: isize) -> Option<(*mut AnyObject, *mut AnyObject)> {
        let view = view as *mut AnyObject;
        let parent: *mut AnyObject = msg_send![view, window];
        if parent.is_null() {
            return None;
        }
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let windows: *mut AnyObject = msg_send![app, windows];
        let n: usize = msg_send![windows, count];
        for i in 0..n {
            let w: *mut AnyObject = msg_send![windows, objectAtIndex: i];
            if w != parent && has_title(w, super::MPV_WINDOW_TITLE) {
                return Some((parent, w));
            }
        }
        None
    }

    pub fn enter_pip(view: isize, aspect: f64) -> bool {
        if PIP.load(Ordering::SeqCst) {
            return true;
        }
        unsafe {
            let Some((parent, video)) = windows_of(view) else { return false };
            let style: usize = msg_send![video, styleMask];
            let behavior: usize = msg_send![video, collectionBehavior];
            let level: isize = msg_send![video, level];
            if let Ok(mut s) = SAVED.lock() {
                *s = Some((style, behavior, level));
            }
            PIP.store(true, Ordering::SeqCst);
            let _: () = msg_send![parent, removeChildWindow: video];
            let _: () = msg_send![video, setStyleMask: style | STYLE_RESIZABLE];
            let _: () = msg_send![video, setLevel: FLOATING_LEVEL];
            let _: () = msg_send![video, setCollectionBehavior: JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY];
            let _: () = msg_send![video, setIgnoresMouseEvents: false];
            let _: () = msg_send![video, setMovableByWindowBackground: true];
            let _: () = msg_send![video, setHasShadow: true];
            let aspect = if aspect.is_finite() && aspect > 0.2 && aspect < 5.0 { aspect } else { 16.0 / 9.0 };
            let size = NSSize::new(PIP_WIDTH, (PIP_WIDTH / aspect).round());
            let _: () = msg_send![video, setContentAspectRatio: size];
            let screen: *mut AnyObject = msg_send![parent, screen];
            let area: NSRect = if screen.is_null() {
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 800.0))
            } else {
                msg_send![screen, visibleFrame]
            };
            let origin = NSPoint::new(
                area.origin.x + area.size.width - size.width - PIP_MARGIN,
                area.origin.y + PIP_MARGIN,
            );
            let _: () = msg_send![video, setFrame: NSRect::new(origin, size), display: true];
            let _: () = msg_send![video, setFrameOrigin: origin];
            let _: () = msg_send![video, orderFrontRegardless];
            let _: () = msg_send![parent, orderOut: std::ptr::null::<AnyObject>()];
            true
        }
    }

    pub fn exit_pip(view: isize) {
        if !PIP.swap(false, Ordering::SeqCst) {
            return;
        }
        unsafe {
            let Some((parent, video)) = windows_of(view) else { return };
            if let Some((style, behavior, level)) = SAVED.lock().ok().and_then(|mut s| s.take()) {
                let _: () = msg_send![video, setStyleMask: style];
                let _: () = msg_send![video, setCollectionBehavior: behavior];
                let _: () = msg_send![video, setLevel: level];
            }
            let _: () = msg_send![video, setMovableByWindowBackground: false];
            let _: () = msg_send![video, setContentResizeIncrements: NSSize::new(1.0, 1.0)];
            let _: () = msg_send![parent, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
        attach(view);
    }

    /// The web page itself: Tauri's view is a container whose first subview is the
    /// WKWebView that takes the keys.
    unsafe fn page_view(container: *mut AnyObject) -> *mut AnyObject {
        let subs: *mut AnyObject = msg_send![container, subviews];
        let n: usize = msg_send![subs, count];
        for i in 0..n {
            let v: *mut AnyObject = msg_send![subs, objectAtIndex: i];
            let is_web: bool = msg_send![v, isKindOfClass: class!(WKWebView)];
            if is_web {
                return v;
            }
        }
        container
    }

    pub fn attach(view: isize) -> bool {
        if PIP.load(Ordering::SeqCst) {
            return true;
        }
        unsafe {
            let Some((parent, video)) = windows_of(view) else { return false };
            patch_video_class(video);
            // Give the keyboard back to the interface if mpv's window has it, or if no
            // window does (after switching to full screen, for one). A dialog that has
            // the keyboard keeps it.
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let active: bool = msg_send![app, isActive];
            let key: *mut AnyObject = msg_send![app, keyWindow];
            if active && (key.is_null() || key == video) {
                let _: () = msg_send![parent, makeKeyWindow];
            }
            // Changing a window's style (full screen does) drops its keyboard target, so
            // keys go nowhere until the page is clicked. Hand them back to the page.
            let container = view as *mut AnyObject;
            let responder: *mut AnyObject = msg_send![parent, firstResponder];
            if responder.is_null() || responder == parent || responder == container {
                let _: bool = msg_send![parent, makeFirstResponder: page_view(container)];
            }
            let video_main: bool = msg_send![video, isMainWindow];
            if video_main {
                let _: () = msg_send![parent, makeMainWindow];
            }
            let current: *mut AnyObject = msg_send![video, parentWindow];
            if current != parent {
                let _: () = msg_send![video, setIgnoresMouseEvents: true];
                let _: () = msg_send![video, setHasShadow: false];
                // Keep mpv's window out of the Dock and Window menus: it's part of the main window.
                let _: () = msg_send![video, setExcludedFromWindowsMenu: true];
                let _: () = msg_send![parent, setIgnoresMouseEvents: false];
                let behavior: usize = msg_send![parent, collectionBehavior];
                let behavior = (behavior & !FULL_SCREEN_PRIMARY) | FULL_SCREEN_NONE;
                let _: () = msg_send![parent, setCollectionBehavior: behavior];
                let _: () = msg_send![parent, addChildWindow: video, ordered: NS_WINDOW_BELOW];
            }
            let parent_number: isize = msg_send![parent, windowNumber];
            let _: () = msg_send![video, orderWindow: NS_WINDOW_BELOW, relativeTo: parent_number];
            // Cover exactly the page's visible area: the player's position (video_rect) is
            // measured in it. The web view also runs under the title bar (the page starts
            // below it), so keep only the bottom part the page uses.
            let bounds: NSRect = msg_send![container, bounds];
            let in_window: NSRect = msg_send![container, convertRect: bounds, toView: std::ptr::null::<AnyObject>()];
            let mut on_screen: NSRect = msg_send![parent, convertRectToScreen: in_window];
            let page_h = f64::from_bits(VIEWPORT_H.load(Ordering::SeqCst));
            if page_h > 0.0 && page_h < on_screen.size.height {
                on_screen.size.height = page_h;
            }
            let _: () = msg_send![video, setFrame: on_screen, display: true];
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

/// The page's visible size, from the interface; the video window matches it on macOS.
#[cfg(target_os = "macos")]
pub fn set_viewport(_w: f64, h: f64) {
    mac::VIEWPORT_H.store(h.to_bits(), std::sync::atomic::Ordering::SeqCst);
}

#[cfg(not(target_os = "macos"))]
pub fn set_viewport(_w: f64, _h: f64) {}

#[cfg(target_os = "macos")]
pub fn keep_video_below(parent: isize) {
    attach_with_retry(parent, 40);
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn keep_video_below(_parent: isize) {}

#[cfg(target_os = "macos")]
pub fn pip_active() -> bool {
    mac::PIP.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(not(target_os = "macos"))]
pub fn pip_active() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn set_pip(parent: isize, on: bool, aspect: f64) {
    mac::on_main(move || {
        if on {
            if !mac::enter_pip(parent, aspect) {
                eprintln!("[player] picture in picture: mpv video window not found");
            }
        } else {
            mac::exit_pip(parent);
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn set_pip(_parent: isize, _on: bool, _aspect: f64) {}
