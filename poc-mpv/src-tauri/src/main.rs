#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod mpv;

use serde::Serialize;
use std::sync::{Arc, OnceLock};
use tauri::{Emitter, Manager};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static MPV: OnceLock<Arc<mpv::Mpv>> = OnceLock::new();
static HOST: OnceLock<isize> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn mpv() -> Result<&'static Arc<mpv::Mpv>, String> {
    MPV.get().ok_or_else(|| "mpv not initialised".to_string())
}

#[tauri::command]
fn mpv_load(url: String) -> Result<(), String> {
    let m = mpv()?;
    m.command(&["stop"])?;
    m.command(&["loadfile", &url, "replace"])
}
#[tauri::command]
fn mpv_command(args: Vec<String>) -> Result<(), String> {
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    mpv()?.command(&a)
}
#[tauri::command]
fn mpv_set(name: String, value: String) -> Result<(), String> {
    mpv()?.set(&name, &value)
}
#[tauri::command]
fn mpv_get(name: String) -> Result<Option<String>, String> {
    Ok(mpv()?.get(&name))
}
fn mpv_window_to_bottom() -> bool {
    let Some(&main) = HOST.get() else { return false };
    unsafe {
        let class = wide("mpv");
        let h = FindWindowExW(main as HWND, std::ptr::null_mut(), class.as_ptr(), std::ptr::null());
        if h.is_null() {
            return false;
        }
        SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        true
    }
}
#[tauri::command]
fn video_rect(x: f64, y: f64, w: f64, h: f64, cw: f64, ch: f64) -> Result<(), String> {
    let m = mpv()?;
    let r = |v: f64| format!("{:.5}", v.clamp(0.0, 1.0));
    m.set("video-margin-ratio-left", &r(x / cw))?;
    m.set("video-margin-ratio-top", &r(y / ch))?;
    m.set("video-margin-ratio-right", &r((cw - x - w) / cw))?;
    m.set("video-margin-ratio-bottom", &r((ch - y - h) / ch))?;
    mpv_window_to_bottom();
    Ok(())
}
#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, on: bool) -> Result<(), String> {
    window.set_fullscreen(on).map_err(|e| e.to_string())
}
#[tauri::command]
fn resize_window(window: tauri::WebviewWindow, w: f64, h: f64) -> Result<(), String> {
    window.set_size(tauri::LogicalSize::new(w, h)).map_err(|e| e.to_string())
}
#[tauri::command]
fn log(line: String) {
    println!("[ui] {line}");
}
#[tauri::command]
fn autotest() -> bool {
    std::env::var("POC_AUTOTEST").is_ok()
}

#[derive(Serialize, Clone)]
struct Stats(serde_json::Map<String, serde_json::Value>);

const STAT_PROPS: &[&str] = &[
    "path", "media-title", "file-format", "time-pos", "duration", "pause",
    "width", "height", "container-fps", "estimated-vf-fps", "video-codec", "video-format",
    "video-params/pixelformat", "video-params/gamma", "video-params/primaries", "hwdec-current",
    "audio-codec-name", "audio-params/channel-count", "audio-params/samplerate",
    "current-tracks/audio/title", "current-tracks/audio/lang", "aid",
    "current-tracks/sub/title", "sid", "track-list/count",
    "video-bitrate", "audio-bitrate", "cache-speed", "demuxer-cache-duration", "demuxer-cache-state",
    "frame-drop-count", "decoder-frame-drop-count", "avsync", "current-vo", "gpu-context",
    "display-width", "display-height", "display-fps", "stream-open-filename",
];

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            mpv_load, mpv_command, mpv_set, mpv_get, video_rect, set_fullscreen, resize_window, log, autotest
        ])
        .setup(|app| {
            let win = app.get_webview_window("main").expect("main window");
            if std::env::var("POC_AUTOTEST").is_ok() {
                let _ = win.set_always_on_top(true);
                let _ = win.set_position(tauri::PhysicalPosition::new(40, 40));
                let _ = win.set_focus();
            }
            let parent = win.hwnd()?.0 as isize;
            HOST.set(parent).ok();
            println!("[poc] main hwnd {parent:#x} (mpv creates its own child window inside it)");

            let dll = std::env::current_exe()?.with_file_name("libmpv-2.dll");
            let m = Arc::new(mpv::Mpv::load(&dll)?);
            let wid = (parent as usize as u32).to_string();
            for (k, v) in [
                ("wid", wid.as_str()),
                ("vo", "gpu-next"),
                ("gpu-context", "d3d11"),
                ("hwdec", "auto-safe"),
                ("idle", "yes"),
                ("force-window", "yes"),
                ("keep-open", "yes"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("input-cursor", "no"),
                ("cursor-autohide", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("background-color", "#000000"),
                ("cache", "yes"),
                ("demuxer-max-bytes", "32MiB"),
                ("demuxer-max-back-bytes", "8MiB"),
                ("network-timeout", "10"),
                ("user-agent", "IPTV-PoC/0.1"),
                ("terminal", "no"),
            ] {
                m.set_option(k, v)?;
            }
            m.init()?;
            MPV.set(m.clone()).ok();
            std::thread::spawn(|| {
                for i in 0..100 {
                    if mpv_window_to_bottom() {
                        println!("[poc] mpv child window found after {} ms, moved to bottom", i * 50);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                println!("[poc] WARNING: mpv child window not found");
            });

            let h = app.handle().clone();
            let me = m.clone();
            std::thread::spawn(move || loop {
                let (id, log) = me.wait_event(1.0);
                if let Some(l) = log {
                    println!("[mpv] {l}");
                }
                let name = mpv::event_name(id);
                if id == 17 {
                    mpv_window_to_bottom();
                }
                if !name.is_empty() {
                    println!("[event] {name}");
                    let _ = h.emit("mpv-event", name);
                }
                if id == 1 {
                    break;
                }
            });
            let h = app.handle().clone();
            let ms = m.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(1000));
                let mut map = serde_json::Map::new();
                for p in STAT_PROPS {
                    if let Some(v) = ms.get(p) {
                        map.insert((*p).to_string(), serde_json::Value::String(v));
                    }
                }
                let _ = h.emit("mpv-stats", Stats(map));
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
