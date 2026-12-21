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

#[cfg(not(windows))]
pub fn keep_video_below(_parent: isize) {}
