# Working on AlterTV

## Branches

- `main` is always releasable: it builds, `cargo test --lib` passes, `npx tsc -b` passes.
- Work happens on short-lived branches cut from `main`:
  - `feat/<topic>` new feature (e.g. `feat/custom-groups`)
  - `fix/<topic>` bug fix
  - `chore/<topic>` tooling, dependencies, repo setup
  - `docs/<topic>` documentation only
- Merge back with a pull request on GitHub, or locally with `git merge --no-ff` so the branch stays visible in history.
  Delete the branch after merging.
- Never commit straight to `main`.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary` in the imperative, ≤ 72 chars.

```
feat(vod): resume movies from the last position
fix(player): keep one connection when zapping fast
docs(readme): record provider check results
```

Types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `chore`, `build`. Scopes: `player`, `import`, `epg`,
`search`, `vod`, `ui`, `db`, `mockup`, `poc`.

## Versions

[Semantic Versioning](https://semver.org/). The version lives in three places and must match:
`app/package.json`, `app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json`.

- `0.x` while features are still landing; minor bump per finished phase/feature set, patch for fixes.
- Release = bump the three files in a `chore/release-x.y.z` branch, merge, then tag on `main`:
  `git tag -a vX.Y.Z -m "..." && git push origin vX.Y.Z`.
- Changes are listed in `CHANGELOG.md` under `Unreleased` as they merge.

## Never committed

Provider credentials, cached provider responses (`research/*` except notes and scripts), databases, logs, build
output, `app/dev-data/`. Check before pushing:

```
git grep -nE "username=|password=|player_api" -- . ':!*.md' ':!CONTRIBUTING.md'
```

## Code conventions

- No comments in code. Every shortcut or workaround goes in the "Shortcuts taken" table in `app/README.md`.
- Never contact the provider from tests or during development; use `IPTV_DEV_DATA` / `IPTV_DEV_STREAM` /
  `IPTV_DEV_VOD_STREAM`. Real-provider checks are explicit, one connection at a time, with `active_cons` checks.
