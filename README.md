# AlterTV

An IPTV player for Windows and macOS, in the spirit of TiviMate: live TV with a
programme guide, catchup, recordings, movies and series. Built with Tauri 2,
React + TypeScript, Rust, SQLite and libmpv.

> **AlterTV does not provide any content.** It ships with no channels, playlists,
> streams or provider accounts. To watch anything you add your own playlist
> (Xtream Codes login or M3U link) from a service you subscribe to. Only use it
> with content you have the right to access. AlterTV is not affiliated with any
> IPTV provider or with TiviMate.

## Download

Builds of each change are on the repository's **Actions** tab (**Build** workflow,
artifacts `AlterTV-windows-x64` and `AlterTV-macos-arm64`).

- **Windows:** run `AlterTV_<version>_x64-setup.exe` (per-user, no admin rights).
- **macOS (Apple silicon):** open the `.dmg` and drag AlterTV to Applications. The
  build is not notarized, so the first time, right-click AlterTV › **Open**. See
  [`app/MACOS.md`](app/MACOS.md).

## Privacy

Your playlist login stays on your computer, in the app's local database (not
encrypted yet; see [`SECURITY.md`](SECURITY.md)). The app connects only to your
provider and to the logo and poster hosts it lists. There are no accounts, no
telemetry and no update checks.

## Repository

- `app/` — the application (see [`app/README.md`](app/README.md) to build, run
  offline, and for the keyboard shortcuts)
- `mockup/` — clickable HTML design mockup and theme notes
- `poc-mpv/` — libmpv-in-Tauri proof of concept and the local test stream server
- `research/` — provider API notes and helper scripts (cached responses are not
  committed)

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for branches, commits and versioning,
[`CHANGELOG.md`](CHANGELOG.md) for releases, and [`SECURITY.md`](SECURITY.md) to
report a vulnerability.

## License

AlterTV's source code is under the [MIT License](LICENSE).

The installers also contain **libmpv** and **FFmpeg**, which are licensed
separately (GPL-2.0-or-later for the builds used here). Anyone redistributing the
installers must follow those licenses too, including offering their source code:
[mpv](https://github.com/mpv-player/mpv),
[FFmpeg](https://ffmpeg.org/legal.html), Windows builds from
[shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake),
macOS builds from [Homebrew](https://formulae.brew.sh/formula/mpv).
