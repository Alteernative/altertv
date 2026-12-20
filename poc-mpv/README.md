# libmpv-in-Tauri proof of concept — PASSED (2026-12-20)

Tauri 2.13 · WebView2 159 · libmpv (shinchiro 20261210, API 2.7) · Windows, RTX, 2560×1440 @ 180 Hz.
No provider traffic: local ffmpeg-generated media served by `media/server.py` (302 → /edge?token, Range/206).

## Results
| Check | Result |
|---|---|
| a. Video in the preview rect, HTML panels around it | ✅ |
| b. HTML info bar + stats drawn over full-screen video | ✅ |
| c. Preview ↔ full screen without reload (time-pos 5.7 → 11.1 → 17.5 s) | ✅ |
| d. Window resize keeps the video aligned | ✅ |
| e. Real keystrokes reach JS, not mpv (`1`, `a`, Space) | ✅ |
| f. Hardware decoding | ✅ `d3d11va` for H.264 and HEVC Main10 (p010) |
| g. Audio track switch (E-AC3 5.1 → AC3 2.0) + ASS subtitle | ✅ |
| h. HTTP 302 followed, Range/206 seeking | ✅ |
| i. `stop` + `loadfile` (single-connection rule) | ✅ |
| HDR metadata visible | ✅ `video-params/gamma = pq` |
| Read-ahead cap | ✅ fw-bytes plateaus at 33.5 MB = `demuxer-max-bytes=32MiB` |

## What makes it work (keep these in the real app)
1. Window `transparent: true`; `html, body { background: transparent }`. Anything the page doesn't paint is a hole to the video.
2. **`wid` = the Tauri main window HWND, cast to u32** (`hwnd as usize as u32`) — a sign-extended negative wid makes mpv open its own top-level window.
3. mpv creates its own child window (class `"mpv"`, D3D11 flip swapchain). Poll for it after `mpv_initialize` (found after ~200 ms) and `SetWindowPos(HWND_BOTTOM)` so the WebView stays on top.
4. **Don't** render into our own GDI child window: in a transparent Tauri window (no redirection surface) it is never composited — the first attempt showed the desktop instead of the video.
5. Position the picture with `video-margin-ratio-{left,top,right,bottom}` (ratios of the client area), not by moving windows. Full screen = all margins 0. No DPI maths needed.
6. Options: `vo=gpu-next gpu-context=d3d11 hwdec=auto-safe idle force-window keep-open input-default-bindings=no input-vo-keyboard=no input-cursor=no osc=no demuxer-max-bytes=32MiB`.
7. Re-run the push-to-bottom on every `video-reconfig` event (id 17): mpv may recreate its window on VO reinit / GPU reset.
8. Sub-properties of node values (e.g. `demuxer-cache-state/fw-bytes`) don't resolve as strings — read the whole node (JSON string) and parse.
9. Stats: 1 Hz `mpv_get_property_string` snapshot → `emit("mpv-stats")`; events via `mpv_wait_event` thread.

## Shortcuts taken (must be replaced or hardened in the real app)
Code is comment-free by convention; every workaround is listed here instead.

| # | Where | Shortcut | Why it was taken | Proper fix |
|---|---|---|---|---|
| S1 | `main.rs` `mpv_window_to_bottom` | Finds mpv's internal child window via `FindWindowExW(class "mpv")` and forces `HWND_BOTTOM` | The only way found to keep video under the WebView; mpv has no z-order option | Keep, but wrap behind one function, verify on each libmpv upgrade, fail loudly if not found |
| S2 | `main.rs` setup | Polls 100 × 50 ms for that window after `mpv_initialize` | mpv creates the window asynchronously | Trigger on the first `video-reconfig`/`vo` creation event only |
| S3 | `main.rs` event thread | Re-pushes z-order on every `video-reconfig`; event ids hard-coded (`17`, `1`) | Guard against VO reinit recreating the window | Typed event enum from `client.h`, plus a periodic z-order check |
| S4 | `main.rs` stats thread | 1 Hz polling of 39 properties via `mpv_get_property_string`, all values as strings | Fastest to wire | `mpv_observe_property` with typed formats (double/int64/node) |
| S5 | `ui/index.html` `fwBytes` | Regex on the JSON string of `demuxer-cache-state` | Sub-properties of node values don't resolve as strings | Read as `MPV_FORMAT_NODE` in Rust, send a typed struct |
| S6 | `main.rs` `mpv_load` | `stop` then `loadfile replace` without waiting for `end-file` | Simple single-connection attempt | Await `end-file` (or socket close) before opening the next URL; verify with `active_cons` on the real provider |
| S7 | `mpv.rs` | `unsafe impl Send/Sync for Mpv` | libmpv client API is documented thread-safe | Keep, but document and confine to the wrapper |
| S8 | `mpv.rs` | No `Drop`: `mpv_terminate_destroy` is never called, process exit cleans up | PoC lifetime = process lifetime | Implement `Drop` / explicit shutdown on window close |
| S9 | `ui/index.html` `setFs` | `setTimeout(place, 60)` and `(place, 300)` after toggling full screen | Window size settles asynchronously | Drive `place()` from the Tauri resize event / ResizeObserver only |
| S10 | `main.rs` + `ui` autotest | `POC_AUTOTEST`: always-on-top, fixed position, fixed `sleep()` timings; verified by desktop capture (ffmpeg ddagrab) | Background-launched windows open behind other windows; no harness | Event-driven test steps; headless checks on mpv properties |
| S11 | `main.rs` | Errors ignored with `let _ =` / `.ok()` (emit, window ops, `OnceLock::set`) | PoC | Log or propagate |
| S12 | `main.rs` | Hard-coded options (user-agent `IPTV-PoC/0.1`, 32 MiB cache, timeout 10 s) | PoC | Settings + per-source user-agent |
| S13 | `build.rs` / `vendor/` | Prebuilt GPL `libmpv-2.dll` copied next to the exe | Fastest route | LGPL build before any distribution |
| S14 | `main.rs` | `wid` = HWND truncated to `u32` | Required: sign-extended value makes mpv open its own window | Keep (correct on Windows; HWNDs are 32-bit significant) |

## Known fragility / not tested
- Depends on mpv's internal window class name `"mpv"` (FindWindowExW). Re-check on libmpv upgrades.
- Not tested: display scaling ≠ 100 %, full screen on the 2nd monitor, mouse events over the video hole, real provider streams (deliberately).

## Layout
- `src-tauri/src/mpv.rs` — runtime-loaded libmpv binding (libloading, no import lib)
- `src-tauri/src/main.rs` — window/mpv setup, commands (`mpv_load`, `mpv_command`, `mpv_set`, `mpv_get`, `video_rect`, `set_fullscreen`)
- `ui/index.html` — test UI; `POC_AUTOTEST=1` runs the scripted check sequence
- `vendor/` — libmpv-2.dll (GPL build, personal use; not for redistribution as-is)
- `shots/` — verification frames

## Run
```
python media/server.py            # terminal 1
cd src-tauri && cargo build && target/debug/iptv-poc-mpv.exe
```
Keys: 1 live · 2 VOD · Enter full screen · Esc · A audio · S subs · Space pause · X stop
