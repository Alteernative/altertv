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
- The app talks only to your provider (playlist, guide, streams) and to the hosts
  your provider lists for channel logos and posters. It has no accounts, no
  telemetry and no update checks.
- Logins are masked in the app's log output (`username=***`, `/live/***/***/`).
- The interface runs under a strict Content Security Policy; logos and posters
  are fetched by the app itself and shown only if they are images.
