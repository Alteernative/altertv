#!/usr/bin/env python3
"""usage: release-files.py BASE HEAD

Fails unless the changes from BASE to HEAD are a version bump: only the version
files and CHANGELOG.md, and in Cargo.lock only the version of the altertv package.
The Build workflow does not build release PRs, so nothing else may change in one.
"""

import subprocess
import sys
import tomllib

ALLOWED = {
    "CHANGELOG.md",
    "app/package.json",
    "app/package-lock.json",
    "app/src-tauri/Cargo.toml",
    "app/src-tauri/Cargo.lock",
    "app/src-tauri/tauri.conf.json",
}
CARGO_LOCK = "app/src-tauri/Cargo.lock"


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout


def lock_packages(rev):
    data = tomllib.loads(git("show", f"{rev}:{CARGO_LOCK}"))
    packages = data.pop("package", [])
    app = [p for p in packages if p["name"] == "altertv"]
    if len(app) != 1:
        sys.exit(f"::error::{CARGO_LOCK} at {rev} has {len(app)} altertv packages")
    rest = [p for p in packages if p["name"] != "altertv"]
    app = {k: v for k, v in app[0].items() if k != "version"}
    return data, app, rest


base, head = sys.argv[1:3]
changed = git("diff", "--no-renames", "--name-only", base, head).split()
print("Changed files:")
for f in changed:
    print(f"  {f}")
errors = [f"{f} may not change in a release PR" for f in changed if f not in ALLOWED]

if CARGO_LOCK in changed:
    b, h = lock_packages(base), lock_packages(head)
    if b[0] != h[0]:
        errors.append(f"{CARGO_LOCK}: the lockfile header changed")
    if b[1] != h[1]:
        errors.append(f"{CARGO_LOCK}: the altertv package changed beyond its version")
    if b[2] != h[2]:
        errors.append(f"{CARGO_LOCK}: packages other than altertv changed")

for e in errors:
    print(f"::error::{e}")
if errors:
    sys.exit(1)
print("Only version files and the changelog changed.")
