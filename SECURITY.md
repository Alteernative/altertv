# Security

## Reporting a vulnerability

Please report security problems privately, not in a public issue: on GitHub, open
the repository's **Security** tab and choose **Report a vulnerability**. Include
what you found, how to reproduce it, and the AlterTV version (Settings, or the
installer's file name).

You should get a reply within a week. Fixes go into the next release, and the
report is credited in `CHANGELOG.md` unless you prefer otherwise.

Only the latest release is supported.

## What counts

- Anything that sends a playlist login, recordings or other local data anywhere
  other than the user's own provider.
- Logins showing up in logs, error messages or crash output.
- A playlist, guide or poster from a provider being able to run script in the
  app, read local files, or reach the app's internal commands.
- Problems in how the builds are made or published.

Not in scope: the content or behaviour of IPTV providers, and bugs in libmpv or
FFmpeg themselves (please report those upstream).

## How the app handles your data

- Playlist logins are stored **unencrypted** in the app's local SQLite database
  (`iptv.db` in the app's data folder), readable by anyone with access to your
  user account. Keeping them in the system keychain is planned.
- The app talks only to your provider (playlist, guide, streams), to the hosts
  your provider lists for channel logos and posters, and to GitHub, where it
  reads `latest.json` from this repository's releases to check for updates. It
  has no accounts and no telemetry.
- Updates are signed with the project's updater key (minisign, Ed25519). The app
  verifies the signature and the version it was signed for before installing, and
  only accepts updates over HTTPS. The private key is held by the maintainer and
  stored in a protected GitHub environment that only version tags on `main` can
  use, and every release run waits for the maintainer's approval before it can
  read the key. Only admins can create version tags, and nothing that runs on
  pull requests can see the key.
- Logins are masked in the app's log output and in player messages (`username=***`,
  `/live/***/***/`, and the playlist's own username and password wherever they
  appear). The account information saved from the provider doesn't keep them, and
  the edit form never shows the saved password.
- Provider data is treated as untrusted: only http and https stream addresses are
  played, mpv runs with no youtube-dl/yt-dlp, no user config and no scripts, and
  the interface can only send mpv the few commands it uses. Downloads have
  timeouts and size limits, and private-network addresses are only contacted when
  they are the playlist's own server. The main window can only show the app.
- The interface runs under a strict Content Security Policy; logos and posters
  are fetched by the app itself and shown only if they are ordinary images (not
  SVG), with a response policy that forbids scripts.
- Release builds can't read the update signing key. A separate job, which runs
  no build tools, signs the finished files after the maintainer approves the run.
