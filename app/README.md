# AlterTV (app)

Tauri 2 · React 19 + TypeScript · Rust · SQLite (FTS5) · libmpv.

Phase 1: playlists (Xtream Codes, M3U) → live TV with preview, EPG grid, TV guide, search, favourites,
recently watched, reminders, catchup, full-screen player, 4 themes.

Phase 2 (in progress): movies and series (Xtream) — categories, per-category lists, detail pages with provider tech
info, resume / watched state, continue watching, next-episode prompt, search over saved lists.

Provider traffic for movies and series: category names at refresh (2 requests), the whole movie and series catalogue
once a day and on Refresh all (1 request each, `vod_sync.rs`), one list request when a category is opened whose saved
list is missing or older than 26 h (Refresh button forces it), and one info request when a detail page opens (cached
24 h). Nothing is fetched while scrolling, hovering or moving the keyboard focus through categories. Requests run one
at a time: bulk imports 4 s apart, requests the user is waiting for 1 s apart.

## Run (development, no provider traffic)

```
python ../poc-mpv/media/server.py   # local stand-in stream on :8765
./dev.sh                            # = npx tauri dev with the env below
```

| Variable | Effect |
|---|---|
| `IPTV_DEV_DATA` | Every import reads the cached responses in that folder (`../research`) instead of the network |
| `IPTV_DEV_STREAM` | Every playback URL (live and catchup) is replaced by this URL |
| `IPTV_DEV_VOD_STREAM` | Movie and episode URLs are replaced by this URL (`run-offline.cmd` uses the local `vod.mkv`) |
| `IPTV_DEV_CLOCK` | `auto`: when today is outside the saved guide, the app clock is shifted to its middle; or a fixed Unix time. Only with `IPTV_DEV_DATA`; never set it with real streams (catchup URLs use the shifted time) |
| `IPTV_DB` | Database path (dev: `dev-data/iptv.db`) |
| `IPTV_ALLOW_NETWORK=1` | Debug builds refuse provider HTTP and provider streams unless this is set |

Release builds honour the same variables (used to test the release exe offline) but have network enabled unless `IPTV_DEV_DATA` / `IPTV_DEV_STREAM` redirect it.

Installer: `npx tauri build` → `src-tauri/target/release/bundle/nsis/AlterTV_<version>_x64-setup.exe` (per-user
install to `%LOCALAPPDATA%\AlterTV`, Start menu shortcut, uninstaller). The installed app has no dev variables:
empty library, add a playlist in Settings. Icon source: `branding/icon-source.png` (regenerate with
`npx tauri icon branding/icon-source.png -o src-tauri/icons`, then delete the `android`/`ios` folders).

Launchers (release exe): `run-offline.cmd` (cached catalogue + local test videos, no provider traffic) and
`run-real-streams.cmd` (cached catalogue + real provider streams, one connection at a time).

Tests: `cd src-tauri && cargo test --lib` (unit) and `cargo test --lib -- --ignored --nocapture` (imports the cached
257 MB XMLTV and runs search timings).

## Layout

- `src-tauri/src/player/` — libmpv binding (`mpv.rs`), player with the single-connection guard (`mod.rs`), mpv window z-order (`window.rs`)
- `src-tauri/src/import/` — `fetch.rs` (cached files / HTTP with 4 s pacing), `xmltv.rs` (streaming), `m3u.rs` (streaming), `mod.rs` (Xtream / M3U / EPG import)
- `src-tauri/src/vod.rs` — movie/series categories, lists, info parsing (`movie_detail`, `series_detail`), progress
- `src-tauri/src/db.rs` schema, `catalog.rs` queries, `search.rs` sectioned search, `urls.rs` stream URLs, `names.rs` name cleanup
- `src/` — React UI; `store.ts` global state, `actions.ts`, `vod.ts` movies/series actions, `keys.ts` keyboard, `epg.ts` guide cache, `video.ts` video placement
- `src/styles/` — ported mockup CSS (`base.css`, `themes.css`) + `app.css` (video hole, app-only rules)

## Measured (dev profile, cached data)

- Import: 21,911 channels + 797,233 programmes + FTS indexes in ~16 s; database ~500 MB
- Search: 1–17 ms typical, fuzzy fallback ~45 ms
- Rapid zapping: the local test server never saw more than 1 open stream connection
- Movies/series (offline data + local `vod.mkv`): play, ±seek over HTTP Range, resume, end-of-episode prompt, live → movie
  → episode → live switching: 16 stream connections, never more than 1 open

## Shortcuts taken (must be replaced or hardened)

Code is comment-free by convention; every workaround is listed here instead.

| # | Where | Shortcut | Why | Proper fix |
|---|---|---|---|---|
| S1 | `player/window.rs` | Windows: finds mpv's video window by its internal class name `"mpv"` and forces it to `HWND_BOTTOM` | Only way found to keep video under the WebView | Re-verify on every libmpv upgrade; fail loudly (already logs) |
| S2 | `player/window.rs` | Windows: retries 40 × 50 ms to find that window after `video-reconfig` | mpv creates it asynchronously | Hook window creation (`SetWinEventHook`) |
| S3 | `player/mod.rs` | 1 Hz polling of ~35 properties as strings (+2 parsed as JSON) | Fastest to wire | `mpv_observe_property` with typed formats |
| S4 | `player/mod.rs` | Single connection = wait for mpv `end-file` (max 5 s) before `loadfile`; refuses to open if it times out | `end-file` is the closest signal to socket close | Verify against the provider's `active_cons` once; the local server showed max 1 |
| S5 | `db.rs` | Provider credentials stored in plain text in SQLite | Simplest | Windows Credential Manager (DPAPI) |
| S6 | `lib.rs` | `IPTV_DEV_DATA` / `IPTV_DEV_STREAM` apply to *all* sources and *all* playback | Offline development without touching the provider | Fine for dev; never set in release |
| S7 | `urls.rs` | Catchup time is formatted in UTC | Provider timezone is UTC (Africa/Dakar) | Convert with `server_info.timezone` |
| S8 | `import/mod.rs` | M3U: no catchup; VOD entries skipped by URL pattern (`/movie/`, `/series/`); movies/series need Xtream | Phase 1 is live only | Parse `catchup*` attributes; import M3U VOD into the `vod` table |
| S9 | `import/mod.rs` | Each refresh deletes and reinserts the source's rows and rebuilds the *whole* FTS index | Simple and fast enough (~16 s) | Diff by `ext_key`, incremental FTS |
| S10 | `search.rs` | Channel candidates capped at 2000, programme scan at 400 per section (UI shows "400+") | Bounded latency | Paging when a section is expanded |
| S11 | `search.rs` | Fuzzy fallback loads all channels and runs Levenshtein each time | Only runs when nothing matched | Cache normalised names in memory |
| S13 | `src/epg.ts` | Guide cache (6 h chunks) and description cache never evicted | Simple | LRU by chunk |
| S14 | `src/components/Player.tsx` | Channel list in the player renders the whole group (up to ~1000 rows) | Simple | Virtualise like the grid |
| S15 | `src/styles/app.css` | Video hole = a 200vmax box-shadow around the preview, clipped by `.top { overflow: hidden }` | No CSS way to punch a hole in a parent background | Keep; document the constraint for layout changes |
| S16 | `src/components/Settings.tsx` | Read-ahead applies after restart; "Single connection" is display-only (always on) | mpv option set at init | Set `demuxer-max-bytes` at runtime |
| S17 | `src/actions.ts` | Reminders: toast only, checked every 15 s while the app runs | Phase 2 feature | Windows toast notifications |
| S19 | `src-tauri/vendor/` | Prebuilt GPL `libmpv-2.dll` | Fastest route | LGPL build before distribution |
| S20 | `src/components/EpgGrid.tsx` | Hook dependency lint warnings left (deps bucketed by hour on purpose) | Avoids refetch on every scroll pixel | Move fetching into a small scheduler |
| S23 | `import/mod.rs` | M3U channel identity = `tvg-id` + name (favourites survive password changes, but renamed channels lose them) | URL contained credentials | Fuzzy re-match on refresh |
| S24 | `src/components/*` | `useStore(s => s.x)` calls used only to force re-renders; several hook/purity lint warnings (11 total) | Fast port of the mockup | Derive selection in the store; clean up lint |
| S25 | `src-tauri/src/images.rs` | Logos and posters are downloaded by the app even with `IPTV_DEV_DATA` set or network disabled in debug builds | They come from logo CDNs and TMDB, not the stream server | Honour the dev network guard |
| S26 | `lib.rs` | DB writes during an import wait on SQLite's busy timeout (up to 30 s), off the UI thread but slow | One writer at a time in SQLite | Queue writes or shorten the import transaction |
| S27 | `src/actions.ts` | Up/Down zapping in the player waits 500 ms after the last key before opening the stream | Avoid one provider connection per key press | Keep; tune the delay |
| S28 | `src-tauri/src/import/fetch.rs` | Offline data: files named `vod_streams_{cat}`, `series_{cat}`, `vod_info_{id}`, `series_info_{id}` (+ four legacy names mapped by fixed id); anything else returns `offline:` | Research cache | Keep for dev |
| S29 | `src-tauri/src/vod.rs` | Movie/series search is a `LIKE` scan over the saved catalogue | Fast enough on the saved lists | FTS5 table over `vod` |
| S30 | `src-tauri/src/vod.rs` | List TTL 26 h (just over the daily catalogue download), info TTL 24 h, fixed | Bounded provider traffic | Per-source setting |
| S31 | `src-tauri/src/vod.rs` | Watched at ≥ 90 %; a replay stopped under 30 s keeps the watched mark, later progress replaces it | Matches common players | Setting |
| S32 | `src/components/VodView.tsx` | Poster grid renders 120 at a time, more on scroll (not windowed) | Largest cached category is 865 | Window like the EPG grid if categories reach many thousands |
| S34 | `src/vod.ts` | Progress saved every 10 s from the 1 Hz stats feed and on close; a crash loses up to 10 s | Uses existing stats | Save on `end-file` from Rust |
| S35 | `src/vod.ts` | Next episode only from the series page that started playback; Continue watching opens the detail page rather than playing directly | Avoid extra info requests | Keep |
| S36 | — | No trailer playback, no VOD favourites, no "recently added" across categories | Scope | Phase 2 follow-ups |
| S38 | `src-tauri/src/lib.rs` | Movie detail falls back to the list row (no tech info, cast, backdrop) when `get_vod_info` fails or is not cached; Play still works | Offline data has one movie info | Keep |
| S39 | `src/actions.ts` | Volume capped at 100 % (no mpv boost up to 130 %) and applied globally, not per channel | Simple, predictable | Optional boost setting |
| S40 | `run-real-streams.cmd` | Real-stream launcher still reads the catalogue from the cached research files (`IPTV_DEV_DATA`) | Avoid re-downloading 250 MB of guide on a trial account | Normal first-run import once a permanent account exists |
| S41 | `src-tauri/tauri.conf.json` | Installer is unsigned (SmartScreen warns on first run) and has no auto-update | No certificate yet | Code-signing certificate, Tauri updater |
| S42 | `src-tauri/src/catalog.rs` | Group preferences are keyed by the provider's category id (`ext_id`); if a provider renumbers categories, names and order go back to default | Stable across refreshes for Xtream, which is the normal case | Match by name as a fallback |
| S43 | `src/actions.ts` | Moving a group rewrites the order of the whole source (one request, no animation) | Simple, correct | Fine up to a few thousand groups |
| S44 | `src/components/Player.tsx` | Stream-info charts sample the 1 Hz stats feed and keep 150 points (2.5 min); the download scale is 2× the stream bitrate, so the start-up burst is clipped | Simple, no extra polling | Keep |
| S45 | `src-tauri/src/lib.rs` | `IPTV_DEV_CLOCK=auto` moves the whole app clock (guide, now line, reminders, catchup times) into the saved guide's period when today is outside it | Saved guide is from 17–24 Dec; without this the offline guide is empty | Never set with real streams (catchup times would be wrong). Remove when the dev data is refreshed |
| S46 | `src/actions.ts` | Last channel is stored as (source, provider channel id) and restored on start, which starts playback automatically (uses the one provider connection on launch) | Quick resume | Setting to choose: restore selection only / restore and play |
| S47 | `src-tauri/src/player/mod.rs` | Reconnect retries a live stream only after it played; waits 5/10/20 s; the count resets only after a connection stayed up 30 s. The Rust player owns the retries so they can't race zapping or stopping | Simple, bounded | Make the waits and limit settings |
| S48 | `src-tauri/src/player/mod.rs` | "Last error" shows the last mpv HTTP/network line (youtube-dl helper lines skipped), in mpv's English text | mpv messages are stable | Map common HTTP codes to plain text |
| S49 | `src-tauri/src/recording.rs` | Recording uses mpv `stream-record` on the same stream being watched; any playback change (zap, catchup, movie, stop, Esc twice) ends the recording as "stopped" | One connection allowed | Ask before ending, or record in the background from a second connection when the provider allows it |
| S50 | `src-tauri/src/recording.rs` | Scheduler checks every second; a show is only started if the app is running at its start time; a show that was missed while the app was closed is marked as missed, not started late | No background service | Windows scheduled task or service |
| S51 | `src/actions.ts` | Recording folder chosen with the system picker and stored as a plain path | Simple | Check the folder is writable and has free space before recording |
| S52 | `src-tauri/src/recording.rs` | File names use the local start time; no re-encoding, the stream is saved as MPEG-TS as received | Keeps the stream intact | Optional MKV remux |
| S53 | `src-tauri/src/recording.rs` | A manual live recording starts at the moment you press R (the buffer before that is not saved) and stops after 6 hours at most | The stream can't be rewound | Offer a "record from buffer" option |
| S54 | `src/keys.ts` | The player's channel list swallows other keys while it is open (Enter opens it); pressing Enter twice from the guide can open it | Shared key handling | Close the list on any non-navigation key |
| S55 | `src-tauri/src/recording.rs` | A scheduled show whose start time passed while the app was closed is marked "failed: missed" after its end time | No background service (see S50) | Catch up on start-up |
| S56 | `src/components/RecordingsView.tsx` | Play opens the saved file through the player with a fake progress key (source -1), so its progress is not stored | Keeps saved progress for streams separate | Store progress for files too |
| S57 | `src/keys.ts` | Enter in full screen opens the channel list (by design); Enter again selects a channel. Other keys close the list | Keeps the list reachable from the keyboard | Use a dedicated key for the list |
| S58 | `src/components/LiveView.tsx` | Preview buttons are removed from the tab order; the cause of the one-off "preview went empty" on the real stream is not confirmed | Could not reproduce offline | Log the playback stop reason and check it on the next occurrence |
| S59 | `src-tauri/src/lib.rs` | Hiding to the tray stops live playback (unless a recording is running) to free the connection and decoder; WebView2 stays in memory (about 240 MB hidden vs 300 MB playing) | Keeps the provider connection and the decoder free | Suspend the WebView explicitly to save more memory |
| S60 | `src-tauri/src/recording.rs` | The window is shown when a scheduled recording's warning starts, even if it was hidden | The warning must be cancellable | Setting to keep it hidden |
| S61 | `src-tauri/src/lib.rs` | Tray icon position is not verified on screen (Windows hides new icons in the overflow arrow by default) | Checked only through the window state | Check the icon manually once |
| S62 | `src-tauri/src/recording.rs` | Joining paused recording parts polls (every 200 ms, up to 10 s) until each part's size is stable and, on Windows, no other process has it open | mpv closes `stream-record` files after the property change returns; no event says when | An mpv event or property for "recorder closed" |
| S63 | `src-tauri/src/vod_sync.rs` | Daily catalogue download only runs while the app is open, with fixed timings: first check 90 s after start, then hourly; once every 24 h per source, 6 h after a failure, 1 min between downloads | Light on the provider, no background service | Settings; skip unchanged catalogues if providers allow it |
| S64 | `src-tauri/src/images.rs` | Image cache: fixed 30 days unused before deletion, 8 MB per image, 6 downloads at once, failed URLs not retried until restart | Simple, bounded | Settings; size cap for the cache folder |
| S65 | `player/window.rs` | macOS: mpv's `wid` does not work, so mpv's own video window is attached as a child window behind the AlterTV window; found by retrying 40 × 50 ms | Only way found to show video inside the app window | mpv render API (`mpv_render_context`) into the app's view |
| S66 | `player/window.rs` | macOS: replaces methods of mpv's video window class at runtime (`class_replaceMethod`): while attached it refuses keyboard focus and keeps the frame it is given (`constrainFrameRect`); in picture in picture mpv's own behaviour applies | mpv's window takes the keyboard (Escape went to mpv) and stays below the menu bar and notch (video 38 pt too low in full screen) | Same as S65; re-verify on every libmpv upgrade |
| S67 | `player/window.rs` | macOS: the video window's height follows the page height the interface reports with `video_rect`, because the web view runs under the title bar | Lines the video up with the page | Same as S65 |
| S68 | `src-tauri/src/lib.rs` | macOS: on quit, mpv shuts down on another thread while the main thread keeps the run loop going, for at most 8 s | Destroying mpv on the main thread deadlocks: its video thread needs the main thread | Stop mpv before the run loop ends |
| S69 | `src-tauri/src/lib.rs` | macOS: sets `MPVBUNDLE=true` so mpv doesn't replace the Dock icon, and points Vulkan at the bundled MoltenVK (`VK_DRIVER_FILES`) unless already set | mpv sets its own icon when its window opens; `gpu-next` needs Vulkan | Keep; re-check on libmpv upgrades |
| S70 | `mpv-scripts/pip-controls.lua` | macOS: picture-in-picture controls are drawn by an mpv Lua script inside mpv's window; the app turns them on and off with `script-message altertv-pip-mode` | The web view can't draw over mpv's separate picture-in-picture window | Native overlay view |
| S71 | `src-tauri/src/updates.rs`, `.github/workflows/release.yml` | The macOS update path (download, replace the app, relaunch) is built and signed in CI but has not yet been run on a Mac; an app started from the DMG instead of Applications can't replace itself and only shows the error | The Windows path was tested end to end | Update a real Mac install once, then remove this line |
| S72 | `src-tauri/src/guard.rs`, `net.rs` | Private-network addresses are refused unless they are a playlist's own server, but the check resolves the name before ureq connects, so a DNS answer that changes in between (rebinding) is not caught | Covers redirects and fixed addresses; a resolver hook would need a custom ureq connector | Connect to the checked address (custom resolver) |
| S73 | `.github/actions/macos-libmpv` | The macOS libmpv, MoltenVK and their libraries are Homebrew `arm64_sequoia` bottles (pinned by version and SHA-256 in `bottles.lock`), which are built for macOS 15, so the app needs macOS 15 or later | Homebrew has no older arm64 bottles for mpv and FFmpeg; building them is a large CI job | Build libmpv and its dependencies in CI from pinned sources with an older deployment target |
| S74 | `src-tauri/src/import/m3u.rs`, `xmltv.rs` | Downloads are capped (JSON 256 MiB, M3U 512 MiB, XMLTV 1 GiB, after decompression) and guide titles and descriptions at 16 KiB, but a single M3U line is not capped below the file limit | Real files are far below the caps | Read M3U lines with a length limit |
| S21 | `player/mod.rs` | `wid` = HWND truncated to `u32` | Required: sign-extended values make mpv open its own window | Keep (correct on Windows) |

## Real provider check (2026-12-20 18:12, release exe, `dev-data/provider-check.sh`)

One stream at a time, `active_cons` checked before and ~6 s after each stop, ≥ 5 s between provider requests:

| Step | Result | `active_cons` after |
|---|---|---|
| Baseline | — | 0 |
| Live M6 (TS) 12 s | H.264 1920×1080, d3d11va | 0 |
| Catchup M6, programme 14:35–15:10, offset 300 s | `time-pos` 301.5 s of 2096.7 s; frame shows the expected M6 sitcom (UTC formatting S7 holds) | 0 |
| Movie 1386014 (MKV) 12 s + one 30 s seek | duration 6817.8 s, position 10.8 → 51.1 s after seek | 0 |

### Recording from the real provider (2026-12-21 ~23:04 local)

Watching M6 HD, pressing R, 45 s, pressing R again (stream still playing, provider `active_cons` = 1 throughout):

| Check | Result |
|---|---|
| Live stream | H.264 1920×1080, d3d11va |
| Recording while watching | REC badge on, file grew 29 MB → 51 MB, status "done" after stop |
| Saved file | 48 s, H.264 1920×1080 + AAC, plays; frame shows the real programme |
| Connections at the end | 0 after closing the app |

Script: `app/dev-data/real-record-test.sh`.

## Not tested yet

Display scaling ≠ 100 %, second monitor, M3U from HTTP, HLS live format, HDR
output on an HDR display, reminders firing, real provider episode URLs (`/series/…`), provider responses with `info: []` or list-shaped `episodes` (unit-tested only). VOD connection pattern on the
provider: opening an MKV made 3 back-to-back edge connections locally (header, cues at the end, back to the start) and
each seek adds one, all reusing the tokenised URL after the 302; never overlapping locally, but whether the token
survives reuse was confirmed for one movie open + one seek on the provider (above); many rapid seeks are untested.
