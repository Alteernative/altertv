# AlterTV

A desktop IPTV player for Windows and macOS. Add your own Xtream Codes or M3U
playlist and get live TV with a full programme guide, catch-up, recordings,
movies and series, in one fast, keyboard-friendly app.

> **AlterTV does not provide any content.** It ships with no channels, playlists,
> streams or provider accounts. To watch anything you add your own playlist
> (Xtream Codes login or M3U link) from a service you subscribe to. Only use it
> with content you have the right to access. AlterTV is not affiliated with any
> IPTV provider.

![AlterTV: TV guide with a live preview](docs/screenshot-guide.png)

<sub>Shown with a made-up demo playlist and a test stream.</sub>

## Features

**Live TV**
- Programme guide (EPG) grid with a live preview, plus a full-screen TV guide.
- Catch-up on channels that support it: watch past shows, jump back to live.
- Favourites, recently watched, and reminders for upcoming shows.
- Custom groups: rename, reorder or hide groups, or a whole country at once.
- Zapping with the arrow keys or by typing a channel number, and an in-player
  channel list.
- Automatic reconnect when a live stream drops.

**Movies and series** (Xtream Codes)
- Categories, posters, ratings, and detail pages with cast and technical info
  (resolution, codec, HDR, audio).
- Resume where you stopped, watched marks, Continue watching, and a
  next-episode prompt.
- The full catalogue is saved locally once a day, so categories open
  instantly and search finds any title.

**Recording**
- Record what you're watching with one key, pause and resume, stop.
- Schedule a show from the guide. Shows that already aired are recorded
  from catch-up.
- Saved as MPEG-TS, exactly as received. Recordings view with Play and
  Show in folder.

**Player and app**
- libmpv playback with hardware decoding, audio and subtitle selection,
  stream info and live bandwidth charts.
- One connection at a time, for accounts that only allow one.
- Instant search across channels, programmes, movies and series.
- Four themes, system-tray mode, and the app reopens on the channel you
  left.
- macOS: picture in picture.

## How it works

AlterTV is one window with three parts: the interface (React, in a web view),
a core written in Rust (Tauri) that does the importing, storage, recording and
network work, and libmpv, which plays the video in its own window kept behind
the interface.

```mermaid
flowchart TB
  subgraph App["AlterTV"]
    direction LR
    UI["Interface<br/>React + TypeScript<br/>(web view)"]
    Core["Core<br/>Rust + Tauri"]
    MPV["Player<br/>libmpv, hardware decoding<br/>(video behind the interface)"]
    DB[("SQLite<br/>channels, guide, catalogue,<br/>favourites, recordings")]
    UI <-- "commands and events" --> Core
    Core <--> DB
    Core -- "play, record" --> MPV
  end
  Provider["Your IPTV provider<br/>Xtream Codes, M3U, XMLTV"]
  Images["Logo and poster hosts<br/>(cached on disk)"]
  Disk[("Recordings folder<br/>.ts files")]
  Core -- "playlist, guide, catalogue" --> Provider
  Core -- "images" --> Images
  MPV -- "one stream at a time" --> Provider
  MPV -- "recording" --> Disk
```

Everything you browse comes from the local database, so the guide, search and
the movie and series categories open without waiting for the provider:

```mermaid
flowchart LR
  RC["Settings › Refresh channels"] --> CH
  RA["Settings › Refresh all"] --> CH & EPG & CAT
  DAY["Once a day,<br/>while AlterTV is open"] --> CAT
  CH["Channels and groups<br/>(Xtream API or M3U)"] --> DB
  EPG["TV guide<br/>(XMLTV, read as a stream)"] --> DB
  CAT["Movie and series catalogue<br/>(one request each)"] --> DB
  DB[("SQLite with<br/>full-text search")] --> UI["Guide, search,<br/>movies and series"]
```

Many IPTV accounts allow only one stream at a time, so the player closes the
old stream before it opens the next one:

```mermaid
sequenceDiagram
  actor You
  participant UI as Interface
  participant Core as Rust core
  participant mpv as libmpv
  participant P as Provider
  You->>UI: pick a channel
  UI->>Core: play the channel
  Core->>mpv: stop the current stream
  mpv-->>Core: stream closed
  Core->>mpv: open the new stream
  mpv->>P: one connection
  P-->>mpv: video and audio
  Note over Core,mpv: A live stream that drops after playing<br/>is retried after 5, 10 and 20 s
```

## Download and install

Download the latest version from the
[Releases page](https://github.com/Alteernative/altertv/releases/latest):
`AlterTV_<version>_x64-setup.exe` for Windows, `AlterTV-<version>-macos-arm64.dmg`
for macOS. Builds of every change are also on the
[Actions tab](https://github.com/Alteernative/altertv/actions) (open a **Build**
run and look under **Artifacts**; you need to be signed in to GitHub, and they
are kept for 14 days).

**Windows 10 or 11 (64-bit)**
1. Run `AlterTV_<version>_x64-setup.exe`. It installs
   for your user only; no admin rights are needed.
2. The installer isn't code-signed yet, so Windows SmartScreen may warn the
   first time: click **More info** → **Run anyway**.

**macOS 11 or later, Apple silicon (M1 or later)**
1. Open the `.dmg` and drag AlterTV to **Applications**.
2. The app isn't notarised, so the first launch is blocked: right-click
   AlterTV → **Open** → **Open**. Details and a test checklist are in
   [`app/MACOS.md`](app/MACOS.md).

## Getting started

1. Open **Settings** (`,`) and add a playlist: an Xtream Codes server with
   username and password (guide URL optional), or an M3U link with its XMLTV
   guide URL.
2. Wait for the channels and the guide to import; progress shows on the
   playlist card.
3. Pick a channel in the guide and press `Enter` to preview it, `Enter`
   again for full screen.

## Keyboard shortcuts

| Anywhere | |
|---|---|
| `/` or `Ctrl+K` | Search |
| `L` `G` `M` `S` `D` `,` | Live TV, TV Guide, Movies, Series, Recordings, Settings |
| `T` | Next theme |

| Guide | |
|---|---|
| Arrow keys, `Page Up/Down` | Move through channels and time |
| `Home` | Back to now |
| `Enter` | Watch, open catch-up, or set a reminder for a future show |
| `F` | Favourite |
| `R` | Reminder |
| `Backspace` | Previous channel |
| `Esc` | Stop |

| Player | |
|---|---|
| `↑` `↓` | Previous / next channel (live) |
| `0`–`9` | Go to a channel number (live) |
| `Enter` or `←` | Channel list (live) |
| `←` `→` | Seek back / forward (catch-up, movies, episodes) |
| `Space` | Pause (catch-up, movies, episodes) |
| `L` | Back to live (catch-up) |
| `N` | Next episode |
| `R` / `P` | Record / pause recording |
| `M`, `+`, `-` | Mute, volume |
| `A` | Audio and subtitles |
| `I` | Stream info |
| `W` | Picture in picture (macOS) |
| `Backspace` | Previous channel (live) or close (movies, episodes) |
| `Esc` | Close menu, leave full screen or stop |

## Build from source

You need [Node.js](https://nodejs.org/) 22 and [Rust](https://rustup.rs/)
(stable), plus libmpv:

- **Windows:** put `libmpv-2.dll` in `app/src-tauri/vendor/`. The builds use
  the `mpv-dev-x86_64` archive from
  [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases)
  (the exact release is pinned in
  [`.github/workflows/build.yml`](.github/workflows/build.yml)).
- **macOS:** libmpv comes from Homebrew and is bundled into the app; follow
  the steps in [`app/MACOS.md`](app/MACOS.md) or the workflow's macOS job.

```sh
cd app
npm ci
npx tauri build
```

The Windows installer is written to
`app/src-tauri/target/release/bundle/nsis/`. Development mode, offline
testing and the code layout are described in [`app/README.md`](app/README.md).

## Privacy

Your playlist login stays on your computer, in the app's local database (not
encrypted yet; see [`SECURITY.md`](SECURITY.md)). The app connects only to your
provider and to the logo and poster hosts your playlist lists; logos and
posters are cached on disk. There are no accounts, no telemetry and no update
checks.

## Status

AlterTV is young (version 0.5) and developed by one person. Windows is the
main platform; the macOS build is newer and less tested. Known shortcuts and
limitations are listed in [`app/README.md`](app/README.md#shortcuts-taken-must-be-replaced-or-hardened),
and changes in [`CHANGELOG.md`](CHANGELOG.md).

## Repository

- `app/` — the application (Tauri 2, React + TypeScript, Rust, SQLite, libmpv)
- `mockup/` — clickable HTML design mockup and theme notes
- `poc-mpv/` — libmpv-in-Tauri proof of concept and the local test stream server
- `research/` — provider API notes and helper scripts (cached responses are not
  committed)

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for branches, commits and versioning,
and [`SECURITY.md`](SECURITY.md) to report a vulnerability privately.

## License

AlterTV's source code is under the [MIT License](LICENSE).

The installers also contain **libmpv** and **FFmpeg**, which are licensed
separately (GPL-2.0-or-later for the builds used here). Anyone redistributing the
installers must follow those licenses too, including offering their source code:
[mpv](https://github.com/mpv-player/mpv),
[FFmpeg](https://ffmpeg.org/legal.html), Windows builds from
[shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake),
macOS builds from [Homebrew](https://formulae.brew.sh/formula/mpv).
