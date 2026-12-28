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

[Semantic Versioning](https://semver.org/). The version lives in these files and must match:
`app/package.json`, `app/package-lock.json`, `app/src-tauri/Cargo.toml` (and `Cargo.lock`),
`app/src-tauri/tauri.conf.json`.

- `0.x` while features are still landing; minor bump per finished phase/feature set, patch for fixes.
- Changes are listed in `CHANGELOG.md` under `Unreleased` as they merge.

## Releasing

1. In a `release/x.y.z` branch: bump the version files above, add `## [x.y.z] - YYYY-MM-DD` under
   `## [Unreleased]` in `CHANGELOG.md` so the Unreleased entries become that version's (its text
   becomes the release notes and the notes shown in the app), open a PR titled
   `chore: release x.y.z` and merge it. The **Release files** check fails the PR if it changes
   anything else (see `.github/scripts/release-files.py`). The Build workflow skips this PR
   and its merge commit, because the tag build in step 3 builds the same code; run Build by hand
   (Actions › Build › Run workflow) if you want a check before tagging.
2. Tag the merge commit on `main`: `git tag -a vX.Y.Z -m "AlterTV X.Y.Z" && git push origin vX.Y.Z`.
3. The **Release** workflow (`.github/workflows/release.yml`) checks that the tag points to a commit
   on `main` and that the tag, the version files and the changelog agree, then waits for approval:
   open the run and **Review deployments › release › Approve**. It then builds both platforms, signs
   the update files and creates a **draft** release with the installer, the DMG, the macOS update
   archive, `update.json` and `latest.json`.
4. Check the draft, then **Publish** it. That is the moment installed copies start offering the
   update; until then nobody sees it.

To try the pipeline without releasing, run the Release workflow by hand (Actions › Release › Run
workflow): it builds and signs everything and keeps the files as an artifact instead of publishing.

The updater signing key and its password are held by the maintainer and stored as the
`TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secrets of the protected `release`
environment (only `v*` tags and `main` may use it, with the maintainer as required reviewer). A
ruleset lets only admins create, move or delete `v*` tags. Both must be
backed up: if the key is lost, installed copies can't verify any future update and everyone has to
reinstall by hand. The public key is in `app/src-tauri/tauri.conf.json`.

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
