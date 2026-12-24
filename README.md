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
- Programme guide (EPG) grid with a live preview.
- Catch-up on channels that support it: watch past shows, jump back to live.
- Favourites, recently watched, and reminders for upcoming shows.
- Custom groups and channels: in Settings, a tree of countries, groups and channels lets you tick what
  to show (a whole country, a group, or single channels such as only the HD copy) and drag everything into
  order. Groups can also be renamed, reordered or hidden from the guide's group list.
- Custom channel order: press Reorder above the group list, then drag channels into the order you want
  inside a group, or use the right-click menu.
  The order survives playlist refreshes.
- Remembers your audio and subtitle choice per series and per movie.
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
- One connection at a time, for accounts that only allow one, and a clear message when
  another device is already using the account. The status bar shows how many of your
  account's connections are in use (Xtream Codes).
- Instant search across channels, programmes, movies and series.
- Four themes, system-tray mode, and the app reopens on the channel you
  left.
- macOS: picture in picture.
- Updates itself: it checks for a new version when it starts, and one click in
  Settings installs it and restarts. Updates are signed, so only ones from this
  project are accepted.

## How it works

AlterTV is one window with three parts: the interface (React, in a web view),
a core written in Rust (Tauri) that does the importing, storage, recording and
network work, and libmpv, which plays the video in its own window kept behind
the interface.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/diagrams/architecture-dark.svg">
  <img alt="Architecture: the interface sends commands to the Rust core, which reads and writes the SQLite database, asks libmpv to play or record, downloads the playlist, guide and catalogue from the provider, and serves logos and posters from a disk cache. libmpv opens one stream at a time and writes recordings to the recordings folder." src="docs/diagrams/architecture-light.svg">
</picture>

Everything you browse comes from the local database, so the guide, search and
the movie and series lists open without waiting for the provider. The movie and
series catalogue is downloaded for Xtream Codes playlists only.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/diagrams/data-flow-dark.svg">
  <img alt="Data flow: Refresh channels imports channels; Refresh all also imports the XMLTV guide and, for Xtream playlists, the full catalogue, which a daily check also downloads. All of it is written to SQLite with full-text search, and the guide, search and movie views read from there." src="docs/diagrams/data-flow-light.svg">
</picture>

Many IPTV accounts allow only one stream at a time, so the player closes the
old stream and waits for it to end before it opens the next one:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/diagrams/channel-switch-dark.svg">
  <img alt="Switching channel: the interface calls play_channel, the core asks the player to load the stream, the player closes the old stream (waiting up to 5 seconds, and refusing to open a second connection if it stays open), then opens the new one. A live stream that drops after playing is retried after 5, 10 and 20 seconds." src="docs/diagrams/channel-switch-light.svg">
</picture>

Each diagram also has an interactive version where every part links to the code
it was drawn from: [architecture](docs/diagrams/architecture.html),
[data flow](docs/diagrams/data-flow.html) and
[channel switch](docs/diagrams/channel-switch.html). Download one and open it in
a browser; it works offline. Diagrams made with
[Archify](https://github.com/tt-a1i/archify) from the code at commit `cc7daca`.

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

**macOS 15 Sequoia or later, Apple silicon (M1 or later)**
1. Open the `.dmg` and drag AlterTV to **Applications**.
2. The app isn't notarised, so the first launch is blocked: right-click
   AlterTV → **Open** → **Open**. Details and a test checklist are in
   [`app/MACOS.md`](app/MACOS.md).

**Updates**

Versions after 0.5.0 update themselves. AlterTV checks for a new version when it
starts and every 12 hours while it runs; when there is one, an **Update** button
appears in the status bar and **Settings › Updates** installs it and restarts
the app. Playlists, favourites, recordings and settings are kept. Each update is
signed, and the app refuses any file that isn't signed with this project's key.
If you have 0.5.0 or older, install the next version once by hand.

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
| `L` `M` `S` `D` `,` | Live TV, Movies, Series, Recordings, Settings |
| `B` | Expand or collapse the sidebar |
| `T` | Next theme |

| Guide | |
|---|---|
| Arrow keys, `Page Up/Down` | Move through channels and time |
| `N` / `Home` | Back to now in the guide |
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

You need [Node.js](https://nodejs.org/) (the version in [`.nvmrc`](.nvmrc))
and [Rust](https://rustup.rs/) (rustup installs the version in
[`rust-toolchain.toml`](rust-toolchain.toml) on first use), plus libmpv:

- **Windows:** put `libmpv-2.dll` in `app/src-tauri/vendor/`. The builds use
  the `mpv-dev-x86_64` archive from
  [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases)
  (the exact release and the SHA-256 of the archive and of `libmpv-2.dll` are
  pinned in
  [`.github/actions/windows-libmpv/action.yml`](.github/actions/windows-libmpv/action.yml)).
- **macOS:** libmpv and its libraries come from Homebrew bottles pinned by
  version and SHA-256 in
  [`.github/actions/macos-libmpv/bottles.lock`](.github/actions/macos-libmpv/bottles.lock)
  and are bundled into the app; see [`app/MACOS.md`](app/MACOS.md).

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
provider, to the logo and poster hosts your playlist lists, and to GitHub to
check for updates (it reads `latest.json` from this repository's releases and
sends nothing about you or your playlist); logos and posters are cached on
disk. There are no accounts and no telemetry.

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
macOS builds from [Homebrew](https://formulae.brew.sh/formula/mpv) (versions in
[`bottles.lock`](.github/actions/macos-libmpv/bottles.lock)).
