# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/). Versions: [SemVer](https://semver.org/).

## [Unreleased]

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
