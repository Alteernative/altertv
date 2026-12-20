# Where we left off (2026-12-20 ~18:45, v0.3.0)

## State
- Repo: https://github.com/Alteernative/altertv (branches + `--no-ff` merges, tags, see CONTRIBUTING.md).
- Release exe: `app/src-tauri/target/release/altertv.exe`; installer: `bundle/nsis/AlterTV_<version>_x64-setup.exe`.
- Real streams with the cached catalogue: `app/run-real-streams.cmd`.
- Test offline: double-click `app/run-offline.cmd` (cached data + local live.ts / vod.mkv, no provider traffic).
- Shortcuts: `app/README.md` → "Shortcuts taken" (S1–S36). Code stays comment-free.
- Phase 2 started: Movies & Series done (categories, lists on demand, detail pages, resume/watched, continue
  watching, next-episode prompt, VOD in search). Offline data covers category 8175 (movies), 8709 (series),
  movie 1386014 and series 33150 only; other categories show "not in the offline data".

## Testing without touching the user's mouse/keyboard
Launch a separate instance with its own WebView2 folder and DevTools port, then drive it over CDP:
  WEBVIEW2_USER_DATA_FOLDER=app/dev-data/wv2 WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223 ... iptv.exe
  node app/dev-data/cdp.mjs "key:m" sleep:1500 "eval:..." "shot:shots/x.jpg"
Local stream server on a private port so its log is readable: `python poc-mpv/media/server.py 8766`.
Kill processes only by exact PID.

## Waiting on the user
1. DONE 18:12: real-provider check passed (live, catchup, movie + seek; active_cons 0 after each). Results in app/README.md.
   Original plan: Real-provider check before the trial expires (`exp_date` in `research/auth.json`): close IPTV Smarters first,
   then `active_cons`=0 → one live channel ~10 s → 0 → one catchup → 0 → (optional) one movie: play ~10 s,
   one ±30 s seek, close → `active_cons`=0 (seeks open new Range connections; this is where it would fail).
   Only with an explicit yes.
2. Next phase 2 items: custom groups, EPG matching, parental PIN, VOD favourites, trailer button.

## Next (no provider needed)
- Custom groups (hide / reorder / rename), EPG matching by name, auto-reconnect with backoff, credential storage
  (Windows Credential Manager), logo/poster cache, Windows toast reminders, LGPL libmpv build, signing + updater.

## Provider items before the trial ends (need an explicit yes)
- One series episode on the real server (`/series/...`), `active_cons` checks around it.
- Cache a few more movie/series categories and infos for offline work (~10 paced requests).

## Small cleanups queued
- Lint warnings (S24), logo/poster cache (S12/S33), credentials via Windows Credential Manager (S5).
