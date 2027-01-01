# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/). Versions: [SemVer](https://semver.org/).

## [Unreleased]

## [0.6.14] - 2027-01-01

### Added
- The guide and channel list now update by themselves: the guide every 12 hours, the channel list every day. An
  update does not use your stream connection, waits while a recording runs, downloads gently while something plays
  and stops for a moment if the picture starts to run short. While it runs, the top bar shows its progress with a
  Pause button. It finishes without a message; if it fails, AlterTV says so and tries again after 15 min, 1 h, then
  3 h. It can be turned off in Settings › Playlists.
- When the guide has run out, the guide and the channel details say so instead of "No programme information".

## [0.6.13] - 2027-01-01

### Changed
- The macOS app now needs macOS 15 Sequoia or later. It said macOS 11, but the player libraries it ships
  were already built for a newer macOS. Those libraries are now fixed versions, checked in every build.
- AlterTV now tells the provider its own name (AlterTV) instead of pretending to be TiviMate, for the channel
  lists, the guide, logos and playback.

## [0.6.12] - 2026-12-28

### Added
- When your account is in use on another device, AlterTV now waits and starts the channel by itself as soon as
  the provider lets it in (it asks again every 3 s for up to 2 minutes). The preview and full screen show the time
  left, Cancel and Try now. Other errors are shown at once, as before.

## [0.6.11] - 2026-12-27

### Fixed
- The Record button in full screen no longer blinks when nothing is being recorded (seen on macOS and wherever
  animations are on). Only real recordings blink.
- The full-screen controls keep the same height when a recording starts or stops.

## [0.6.10] - 2026-12-26

### Changed
- The channel list in the player opens and scrolls much faster in large groups: only the rows on screen are drawn.
  Rows without a programme are now as tall as rows with one.

### Fixed
- The channel list in the player shows what is on for every channel that has guide data, not only for channels the
  guide behind it had already loaded.
- After a playlist refresh, the channel you are watching stays marked in the player's list and Up/Down carry on from
  it. Channels no longer get new internal numbers when the provider adds or removes channels.
- The guide no longer goes blank for a moment when a refresh finishes, and keeps the same time and channel in view
  when the new guide starts on another day.

## [0.6.9] - 2026-12-24

### Added
- M3U playlists: catch-up works when the playlist announces it (`catchup`, `catchup-source`, `catchup-days`). Refresh
  the playlist once to see it. Channels whose catch-up cannot play no longer show the badge.
- Settings › Groups & channels works with the keyboard: arrows browse, Space ticks, Alt + ↑ ↓ moves the row.

### Changed
- The preview's buttons are larger and grouped at the top; during catch-up, "Live" sits next to the title instead of
  covering the volume button.
- Settings › Groups & channels: the handle to move a row is larger and always visible.
- Updates: AlterTV now checks that your macOS is recent enough before offering a new version, and says which one is
  needed. This version still installs on macOS 11 or newer, but its video libraries are built for macOS 26, so video
  may not play on an older macOS. The next versions will need macOS 15 or newer. Older copies of AlterTV update to
  this version first.

### Fixed
- Refreshing the guide no longer blocks the app: saving a favourite, a watch position or a setting during a guide
  refresh used to fail with "database is locked". The new guide is written in small steps and switched in at once.
- Removing a playlist can no longer leave the database in a state where later changes are lost. It is refused while
  the playlist refreshes or one of its recordings runs; its scheduled recordings are cancelled, finished ones kept.
- An empty or broken answer from the provider no longer wipes what was saved: an expired or rejected login fails
  the refresh, and an empty channel list, guide or category list (live, movies or series), or a page that is not
  a playlist, keeps the saved data. The refresh message says what was kept.
- Logins containing & # % ? / or spaces work (they are encoded in every provider address).
- Channels without a known category appear in an "Uncategorised" group instead of nowhere.
- M3U playlists: scheduled recordings start instead of always failing.
- Hiding to the tray no longer freezes the window while the stream closes, and opening AlterTV again while it runs
  brings back the same window as the tray icon does.
- macOS: the video is attached to the window mpv reports instead of being searched for by its title.
- Search: hidden channels and hidden groups stay out of the results, group counts match the sidebar, renamed
  groups are found by their new name, catch-up only lists shows still within each channel's catch-up window, and
  results are no longer cut short before being ranked or filtered by country.
- Channel logos that failed during a short network drop load again instead of staying blank until restart.
- Database upgrades run as numbered migrations and stop with a clear message on failure instead of being ignored.
- Recordings:
  - a short network drop no longer ends a live recording: it carries on into a new part when the stream
    reconnects, and the parts are joined at the end;
  - a catch-up recording counts as done only when the whole show came through, and says how far it got
    otherwise; a stream that never played is marked as failed instead of saved;
  - when a recording ends and closes its stream, the player says so instead of still showing the channel as live;
  - a recording that was paused or lost its connection has the right length and can be searched from start to end;
  - a scheduled recording that was missed says what held it back: another recording, no recordings folder, or the
    app not running;
  - pressing a channel number or arrow just before a scheduled recording starts no longer stops that recording,
    and neither does pressing Enter on the show being recorded;
  - joining the parts of a paused or reconnected recording is safe if the app or the PC stops halfway, and it is
    finished at the next start; quitting during a recording no longer leaves parts that cannot be played;
  - scheduled recordings keep recording the right channel after a playlist refresh;
  - older recordings stay listed and usable however many there are, and a slow recordings drive no longer slows
    the app;
  - stopping or cancelling a recording only says so when it worked, and errors are shown instead of dropped;
  - a scheduled recording that starts while a movie or episode plays no longer overwrites its resume position;
  - the size of a running recording grows as it records, and a recording whose parts could not be joined says
    why, can still be shown in its folder, and is joined again when you play it.
- Picture in picture only reports that it is on once it is, and leaving it always brings the window back.
- Windows: the video stays behind the app's controls even when its window is slow to appear (the app no longer
  searches for it and gives up after 2 seconds).
- Moving through groups or channels quickly no longer lets a slow, older answer replace the newer one (channel
  list, guide, programme details, movie and series pages and categories).
- After a list reloads (for example Recently watched after tuning), the same channel stays selected instead of
  whichever channel took its place.
- Start-up keeps the last channel selected with the guide on the current time, and a damaged saved channel no
  longer stops the app from starting.
- Esc, closing the player or hiding to the tray cancels a pending number-key or arrow zap.
- Actions that fail now say so instead of doing nothing, whether they come from a button, a menu or a key. If a
  stream could not be stopped, the player says so instead of looking stopped.
- Posters and logos that fail to load show their placeholder without breaking the page.
- In a small window, the programme details no longer run over the preview; long text is shortened instead.
- The guide lands on the right row the first time at every density; the player's top bar no longer draws a line
  across the video; Stream info's uptime counts from when the stream started.
- Recordings, playlists and reminder counts update from the app's own events instead of checking every few
  seconds; playlist cards show when a refresh or a catalogue update starts and ends.
- A requested connections check is no longer dropped while another one runs; the sidebar follows its real slide
  (including with animations off); the recording countdown no longer shows "0 s" for a moment.

## [0.6.8] - 2026-12-23

### Added
- Choose the countries shown in Search: Settings › Search › Countries in Search. Remove a country with its ×,
  add one from "Add a country…" (the playlist's countries, biggest first). The Search window shows them in that
  order, with an Edit button that opens this setting. Preferred country offers the countries you picked.
- More country names in Settings › Groups & channels (Sweden, Malaysia, Argentina, Kurdish and others).

### Removed
- TV Guide is gone from the sidebar (and its G shortcut): Live TV shows the same guide under the preview. If
  you last used TV Guide, AlterTV now opens on Live TV.

### Fixed
- No more white square at the bottom right of the guide, where its two scrollbars meet. Every list, Search
  included, now has the same thin dark scrollbar.
- Search by country now finds every channel of that country. "On now", "Upcoming" and "Catchup" used to miss
  channels whose name has no country prefix (or another one, like "ALB" in the AL groups); the preferred
  country ranks them the same way.

## [0.6.7] - 2026-12-23

### Changed
- Keyboard shortcuts are no longer shown all over the app: the bar of key hints at the bottom and the key letters
  in the sidebar are gone. Settings › Keyboard shortcuts lists them all (Show shortcuts). Every shortcut still
  works.
- The "Connections in use" counter moved to the right of the top bar; the bottom bar is gone, so the guide and
  lists are a little taller.

### Fixed
- In Settings, the section links at the top now highlight the last sections when you scroll to the bottom.

## [0.6.6] - 2026-12-23

### Changed
- When an update is available, the sidebar shows it on Settings: a dot on the icon, and an "Update" tag (the
  download percentage while it downloads) when the sidebar is open. Clicking it opens Settings › Updates. The
  update button in the bottom bar is gone.

## [0.6.5] - 2026-12-23

### Added
- Settings › Groups & channels is a tree of countries › groups › channels. Tick or untick at any level to show
  or hide it; a box shows – when only part of it is shown, so you can keep, say, only the HD copies of a
  group. Hidden channels stay hidden after a playlist refresh. Search finds countries, groups and channels;
  All / Shown / Hidden filters the list; drag the grip, or press Alt + ↑ ↓, to reorder countries, groups or
  channels. Reset also brings hidden channels back.
- Settings has section links at the top that stay in view while you scroll.

### Changed
- Catch-up works like live TV in Live TV: Enter on a past show plays it in the preview, with a CATCH-UP badge,
  a progress line and a Live button; Enter again or a double-click goes full screen, and Esc from full screen
  comes back to the preview, still playing. Space pauses the preview. Live (or L) goes back to the live channel
  at the same size: in the preview from the preview, full screen from full screen. In the TV Guide, catch-up
  still opens full screen.

## [0.6.4] - 2026-12-23

### Fixed
- Live TV and TV Guide: the red "now" line and its time label no longer show over or between the channel names
  when you scroll ahead in time; the channel column now covers them.
- Home jumps back to the current time from anywhere in the guide, also from the group list and on channels
  without guide data (it did nothing there). N does the same.

### Added
- When the current time is off screen in the guide, the top-left corner shows "● Now 23:38"; click it, or press
  N, to jump back.

## [0.6.3] - 2026-12-22

### Changed
- Sidebar: it is either expanded (icons, names and shortcuts) or collapsed to icons, and slides between the two
  with the page moving alongside it. Toggle it with the panel button at the top left of the page, by clicking
  the sidebar's edge, or with B; AlterTV remembers the choice. Collapsed, hovering an icon shows its name.
  It no longer opens when the mouse passes over it, and the Sidebar option in Settings is gone.
- A slim bar at the top of each page holds the sidebar button and shows where you are (for example
  Live TV › News).

## [0.6.2] - 2026-12-22

### Changed
- The status bar shows the connections in use ("0 / 1 Connections in use", red when another device has
  them all) instead of the theme button. It is checked when AlterTV starts, a few seconds after a stream
  starts or stops, every 5 minutes while the window is shown, and when you click it. Themes are in
  Settings › Appearance, and T still switches to the next one.
- Developer launches show the connections too: with the real provider's streams the count comes from the
  provider; with the local test streams it counts AlterTV's own stream against the saved account limit.

## [0.6.1] - 2026-12-22

### Fixed
- Settings › Updates: the notes of a new version are shown as headings and bullet points instead of raw
  text with Markdown marks.

## [0.6.0] - 2026-12-22

### Added
- Connections in use (Xtream Codes): the playlist card in Settings shows how many of the account's
  connections are in use, and says when it is this device or another one (click it to check again). When a
  stream or a recording fails because every connection is taken, the message says so, for example "Your
  account is already in use on another device (1 of 1 connections in use, according to your provider)".
  Right after you switch channel the provider may still count your previous stream for a minute; the
  message then says so instead of blaming another device. The count is only asked when Settings opens and
  when a stream fails.
- Audio and subtitle choices are remembered: pick a track in the player and the same language is used
  for every episode of that series (other seasons and the next episode too) or for that movie next time.
  Turning subtitles off is remembered as well. A subtitle kind such as SDH or Forced is matched when the
  episode has it. Settings › Player › Remembered audio and subtitles forgets them.
- Reorder button in the guide's group list: while it is on, drag groups in the list and channels in the guide
  into your own order (Done or Esc turns it off, so nothing moves by accident).
- Channel order: drag a channel up or down in the guide to move it within its group, or use Move to top,
  Move up, Move down and Move to bottom in its right-click menu. The order is kept when the playlist is
  refreshed, new channels from the provider go at the end, and Reset channel order brings back the
  provider's order. Channel numbers don't change.
- Group order by dragging: drag a group up or down in the guide's group list, or use the Order list in
  each playlist's Groups card in Settings (drag, or the arrow buttons).

- Updates: AlterTV checks GitHub for a new version when it starts and every 12 hours, shows an Update
  button in the status bar, and Settings › Updates installs it and restarts the app. Updates are signed
  and verified before they are installed, and never while a recording is running. Releases are built,
  signed and drafted by a new Release workflow when a version tag is pushed.

### Security
- The player only accepts the commands and settings the app itself uses (pause, seek, volume, mute, audio
  and subtitle track); anything else sent to it is refused.
- Channels, movies and episodes only play http and https addresses, and recordings only play their own
  file. A playlist entry pointing to a file, a network share or another kind of address (rtmp, rtsp, udp...)
  is skipped on import, and the refresh message says how many were skipped.
- mpv no longer runs youtube-dl/yt-dlp or loads scripts and built-in helper scripts.
- Downloads of playlists, guides and catalogues have connection and response timeouts and size limits, and
  addresses on your private network (router, NAS, localhost) are only contacted when they are your
  playlist's own server, also after redirects. The same applies to logos and posters.
- Logos and posters must be ordinary images (SVG is refused) and are served with a policy that forbids
  scripts. The image cache is limited to 1 GiB.
- The main window can only show the app itself.
- Logins are masked in player messages and stream titles, including M3U addresses that carry them in the
  path. The account information saved from the provider no longer keeps the username and password, and
  editing a playlist no longer shows the saved password (leave it empty to keep it).
- A guide with a malformed time offset no longer stops the import or leaves the playlist stuck refreshing.
- Recording file names are shorter than the Windows limit and never overwrite another recording.
- Settings sent by the interface are limited to the known ones, and the recordings folder must exist.
- Release builds no longer have access to the update signing key: a separate job signs the files after
  the build, with approval required, and builds use the exact locked dependency versions.

### Changed
- The sidebar now pushes the page aside when it opens instead of covering it. Settings › Appearance ›
  Sidebar chooses Overlay (the old behaviour), Push or Always open; windows narrower than 1280 px use
  Overlay. The page and the video preview move in one step, without animation.
- Settings › Groups: the reset button is now Reset groups and channel order. Besides group order, names
  and hidden groups, it also puts every group's channels back in the provider's order. It now asks for
  confirmation first.

## [0.5.0] - 2026-12-21

### Added
- macOS build (Apple silicon): video inside the window, picture in picture with play/pause, volume and mute
  controls, menu-bar icon with a recording indicator, Dock icon.
- Movies and series: the whole catalogue downloads in the background once a day (and with Settings › Refresh all),
  so every category opens instantly and search finds any title. Saved lists show at once and refresh quietly when
  old; placeholder cards while a category loads.
- Channel logos and posters load through the app and are cached on disk for 30 days.
- `LICENSE` (MIT), `SECURITY.md`, and a disclaimer in the README: AlterTV provides no content.

### Changed
- Dependencies updated: rusqlite 0.44, quick-xml 0.42 (the guide parser now resolves entities such as `&amp;`
  itself; a full guide import gives identical results), windows-sys 0.101, libloading 0.9, TypeScript 7.1.
- README rewritten: features, install steps, keyboard shortcuts, how it works (diagrams) and a screenshot.

### Security
- Content Security Policy for the interface.
- Playlist logins are masked in the log output and in download errors.
- Builds: Windows and macOS on every pull request into `main`, read-only token, actions pinned to commits,
  libmpv for Windows checked against its SHA-256; Dependabot for actions, npm and Cargo.

### Fixed
- Settings: refresh progress now shows on the playlist card (it always said "Starting…").
- Player: a channel, movie, episode or recording no longer starts paused because the previous one was paused.
  Live TV stayed frozen on its first frame, and Space could not unpause it.
- Recordings: after pausing and resuming a recording, the parts are joined completely and the
  `(part N).ts` files are removed. Before, the last part was sometimes copied while mpv was still writing it
  and left behind next to the recording.
- macOS: Escape and other keys work straight after entering full screen (before, the picture had to be clicked
  first), and mpv's video window no longer takes the keyboard.
- macOS: the video lines up with the interface: it sat 38 pt too low in full screen (mpv kept its window below
  the menu bar and notch) and 32 pt too high in the window's preview (it also covered the title bar).

## [0.4.1] - 2026-12-21

## [0.4.0] - 2026-12-21

### Added
- Live preview in the guide: play/pause button at the top of the preview (hover to show).
- Recordings can be paused and resumed (player: P or the pause button; Recordings view: Pause / Resume) and stopped. A paused
  recording is saved as parts; the parts are joined into one file when the recording stops.
- Only one AlterTV runs at a time: opening it again brings the open window back (restored and maximized).
- Settings › Playlists › Edit: change the address, username, password or guide URL of a playlist without re-entering
  everything. Favourites and reminders are kept.
- Settings › Player › Audio order: original version, English or French first (applies to the next title or channel).
- Closing the window minimizes AlterTV to the system tray (Settings › When I close the window; "Quit" closes it).
  Scheduled recordings keep running while it's hidden, and the window reopens by itself for the 10-second warning.
  Tray menu: Show AlterTV, Quit.
- Recordings view (sidebar, or **D**): recordings now recording, coming up, saved and cancelled or failed, with
  filters, file sizes, Play, Show in folder, Stop, Cancel, and Remove or Delete file. Folder setting stays in Settings.
- Record while watching: press **R** or the record button in the player (live or catchup) to save the stream you are
  watching, with a REC badge while it runs. Live recordings run until you stop them (capped at 6 hours). A catchup
  recording saves the programme as it plays.
- Recordings: right-click a programme in the guide and choose "Record this show…". Upcoming shows start on time:
  a 10-second warning with Cancel or Keep, then the app switches to the channel and records it. Shows that already
  aired are recorded from catchup and wait in a queue while live playback is running.
- Recordings folder: the first recording asks where to save; change it in Settings › Recordings, which also lists
  scheduled, running and finished recordings with Cancel, Stop, Remove and Delete file.
- Live channels reconnect when the connection drops after playing: retries after 5, 10 and 20 s, then stop with
  "Stream could not be opened". Streams that never opened are not retried. Stream info shows the provider's
  reason in a "Last error" row (e.g. HTTP error 404).
- AlterTV reopens where you left it: the last live channel starts playing in the preview, in the TV Guide or Live TV
  view and its group. Catchup and movies/series are not restored.
- Catchup player: a **Live** button (or `L`) jumps back to the live channel.
- Stream info shows two live charts for the last 2.5 min: download speed against the stream's bitrate, and buffer ahead in MB.
- Custom groups: right-click a group in the guide to rename, move (top/up/down/bottom), hide, or hide a whole
  country; Settings › Groups lists countries, hidden groups and a reset. Preferences survive playlist refreshes.
- Offline data: 9 more movie/series categories (~4,500 titles) and 10 more title details (e.g. Friends, District 31
  with 676 episodes), fetched with `research/fetch_more.py` (19 paced requests); a unit test parses every cached file.

## [0.3.0] - 2026-12-20

### Added
- Volume slider and mute on every player (live, catchup, movies, episodes) and on the live preview; `+`/`-`,
  mouse wheel, `M` mute in the player, `F8` mute anywhere; volume and mute remembered across restarts.
- `app/run-real-streams.cmd`: cached catalogue with real provider streams (refuses to start while IPTV Smarters runs).

- `IPTV_DEV_CLOCK` development clock so the offline guide keeps working after the saved data goes stale
  (`run-offline.cmd` and `dev.sh` use `auto`).

- AlterTV name and icon (graphite, amber A, red tally light) for the window, exe and installer.
- Windows installer: `AlterTV_<version>_x64-setup.exe` (NSIS, per-user, no admin), bundles `libmpv-2.dll`;
  clean silent uninstall verified.

### Changed
- Sidebar: Search is the first item.
- Settings: "Minimize to tray when closing" is an On/Off switch (replaces the tray/quit choice).
- Régie theme: removed the "//" decoration in front of section headings.
- Sidebar: Library and Groups headings have icons; TV Guide moved to the end of the navigation.
- Sidebar opens with a short hover delay (180 ms), then slides over 260 ms with the labels fading in; it closes faster (180 ms). Passing the pointer over the edge no longer flashes it open.
- Executable renamed `iptv.exe` → `altertv.exe`; app identifier `com.alteernative.altertv` (fresh app-data folder).
- Audio and subtitle menu in the player moved from `M` to `A` (also `C` and the context-menu key).

### Fixed
- Info panel: the recording controls have their own row under "Next" and their labels no longer overlap.
- While recording, the pause and stop buttons also show in the info panel under the "Next" line.
- Player channel list: keys other than the list's own navigation now close it and act normally (M mutes, R records).
  Keyboard Enter no longer activates the hidden preview buttons.
- Lists refresh on their own: the sidebar's favourite, recent and reminder counts every 5 s, and Movies' continue
  watching every 5 s while open.
- Search: a live channel or programme found while in Movies or Series now opens the Live TV or guide view.
- Sidebar opened over a movie or series detail page is drawn above it, so its labels are no longer cut off.
- TV guide: scrolling to the bottom now shows the last channel fully, above the key-hints bar.
- Esc in full screen on a live channel now leaves full screen first and keeps the channel playing in the preview;
  a second Esc stops it. Double-click and the close button behave the same way on live channels.
- Player bar: volume and all buttons are centred on the progress line (live, catchup, movies, episodes, all themes).
- Esc on a live channel now stops the stream like movies and episodes; the preview has a stop button and Esc in the
  guide stops the preview.

## [0.2.0] - 2026-12-20

### Added
- Movies and series (Xtream): categories, per-category lists loaded on demand, detail pages with provider tech info,
  resume and watched state, continue watching, next-episode prompt, movies and series in search.
- Movie detail falls back to the list entry when the provider gives no info.
- Real-provider check: live, catchup and movie + seek, one connection at a time.

## [0.1.0] - 2026-12-20

### Added
- Xtream Codes and M3U playlists, XMLTV guide import into SQLite with FTS5 search.
- Live TV with preview, EPG grid, TV guide, favourites, recently watched, reminders (with right-click clear), catchup.
- Full-screen libmpv player with stream info, audio and subtitle menu, single-connection guard.
- Four themes (Régie default, Listings, Cinema, Original).
