#!/usr/bin/env python3
"""usage: release-files.py BASE HEAD

Fails unless the changes from BASE to HEAD are a version bump. Only the version
files and CHANGELOG.md may change, without changing their file mode:

  app/package.json, app/src-tauri/tauri.conf.json   only .version
  app/package-lock.json                             only .version and .packages[""].version
  app/src-tauri/Cargo.toml                          only package.version
  app/src-tauri/Cargo.lock                          only the version of the altertv package
  CHANGELOG.md                                      only a new "## [x.y.z] - YYYY-MM-DD" heading
                                                    under Unreleased, with the Unreleased entries
                                                    moved below it

Every new version must be the same valid SemVer version, greater than the old one.
The Build workflow does not build release PRs, so nothing else may change in one.
"""

import collections
import datetime
import json
import re
import subprocess
import sys
import tomllib

PACKAGE_JSON = "app/package.json"
PACKAGE_LOCK = "app/package-lock.json"
TAURI_CONF = "app/src-tauri/tauri.conf.json"
CARGO_TOML = "app/src-tauri/Cargo.toml"
CARGO_LOCK = "app/src-tauri/Cargo.lock"
CHANGELOG = "CHANGELOG.md"
ALLOWED = [CHANGELOG, PACKAGE_JSON, PACKAGE_LOCK, TAURI_CONF, CARGO_TOML, CARGO_LOCK]

SEMVER = re.compile(
    r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-((?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*))?"
    r"(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?"
)
RELEASE_HEADING = re.compile(r"## \[([^\]]*)\] - ([0-9]{4}-[0-9]{2}-[0-9]{2})")


class Fail(Exception):
    pass


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def text(rev, path):
    try:
        return git("show", f"{rev}:{path}").decode("utf-8")
    except subprocess.CalledProcessError:
        raise Fail(f"{path} does not exist at {rev}")
    except UnicodeDecodeError:
        raise Fail(f"{path} at {rev} is not UTF-8")


def tree_entry(rev, path):
    out = git("ls-tree", "-z", rev, "--", path).split(b"\0")
    entries = [e for e in out if e]
    if len(entries) != 1:
        raise Fail(f"{path} does not exist at {rev}")
    mode, kind, _ = entries[0].split(b"\t", 1)[0].split(b" ")
    return mode.decode(), kind.decode()


def no_duplicates(pairs):
    keys = [k for k, _ in pairs]
    dup = sorted({k for k in keys if keys.count(k) > 1})
    if dup:
        raise ValueError(f"duplicate keys {dup}")
    return dict(pairs)


def load_json(rev, path):
    try:
        return json.loads(text(rev, path), object_pairs_hook=no_duplicates)
    except ValueError as e:
        raise Fail(f"{path} at {rev}: {e}")


def load_toml(rev, path):
    try:
        return tomllib.loads(text(rev, path))
    except tomllib.TOMLDecodeError as e:
        raise Fail(f"{path} at {rev}: {e}")


def take(obj, path, *keys):
    for k in keys[:-1]:
        if not isinstance(obj, dict) or not isinstance(obj.get(k), dict):
            raise Fail(f"{path} has no {'.'.join(keys)}")
        obj = obj[k]
    if not isinstance(obj, dict) or not isinstance(obj.get(keys[-1]), str):
        raise Fail(f"{path} has no string {'.'.join(keys)}")
    return obj.pop(keys[-1])


def lock_without_app(data, path):
    packages = data.get("package")
    if not isinstance(packages, list):
        raise Fail(f"{path} has no packages")
    app = [p for p in packages if p.get("name") == "altertv"]
    if len(app) != 1:
        raise Fail(f"{path} has {len(app)} altertv packages")
    return take(app[0], path, "version")


def versions(rev):
    """Returns ({file: [version, ...]}, {file: content without its version fields})."""
    found, rest = {}, {}

    data = load_json(rev, PACKAGE_JSON)
    found[PACKAGE_JSON] = [take(data, PACKAGE_JSON, "version")]
    rest[PACKAGE_JSON] = data

    data = load_json(rev, PACKAGE_LOCK)
    found[PACKAGE_LOCK] = [take(data, PACKAGE_LOCK, "version"), take(data, PACKAGE_LOCK, "packages", "", "version")]
    rest[PACKAGE_LOCK] = data

    data = load_json(rev, TAURI_CONF)
    found[TAURI_CONF] = [take(data, TAURI_CONF, "version")]
    rest[TAURI_CONF] = data

    data = load_toml(rev, CARGO_TOML)
    found[CARGO_TOML] = [take(data, CARGO_TOML, "package", "version")]
    rest[CARGO_TOML] = data

    data = load_toml(rev, CARGO_LOCK)
    found[CARGO_LOCK] = [lock_without_app(data, CARGO_LOCK)]
    rest[CARGO_LOCK] = data

    return found, rest


def canonical(value):
    def tag(o):
        if isinstance(o, (datetime.datetime, datetime.date, datetime.time)):
            return [type(o).__name__, o.isoformat()]
        raise TypeError(f"cannot compare {type(o).__name__}")

    return json.dumps(value, sort_keys=True, ensure_ascii=False, default=tag)


def semver_key(v):
    m = SEMVER.fullmatch(v)
    if not m:
        raise Fail(f"{v!r} is not a SemVer version")
    pre = m.group(4)
    if pre is None:
        pre_key = (1,)
    else:
        pre_key = (0,) + tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return (int(m.group(1)), int(m.group(2)), int(m.group(3))) + (pre_key,)


def blocks(lines, where):
    """Splits changelog lines into (### heading, entry) pairs; an entry is a line and its indented continuation."""
    out, heading, current = [], None, None
    for line in lines:
        bare = line.rstrip("\r")
        if not bare.strip():
            current = None
            continue
        if bare[0] in " \t":
            if current is None:
                raise Fail(f"{CHANGELOG}: indented line with no entry above it in {where}: {bare!r}")
            current.append(line)
            continue
        if bare.startswith("## "):
            raise Fail(f"{CHANGELOG}: unexpected heading in {where}: {bare!r}")
        if bare.startswith("### "):
            heading, current = line, None
            continue
        current = [line]
        out.append((heading, current))
    return [(h, tuple(b)) for h, b in out]


def check_changelog(base, head, version):
    old = text(base, CHANGELOG).split("\n")
    new = text(head, CHANGELOG).split("\n")

    def unreleased(lines, rev):
        idx = [i for i, l in enumerate(lines) if l.rstrip("\r") == "## [Unreleased]"]
        if len(idx) != 1:
            raise Fail(f"{CHANGELOG} at {rev} has {len(idx)} '## [Unreleased]' headings")
        return idx[0]

    ub, uh = unreleased(old, base), unreleased(new, head)
    if old[: ub + 1] != new[: uh + 1]:
        raise Fail(f"{CHANGELOG}: the text above '## [Unreleased]' changed")
    rb = next((i for i in range(ub + 1, len(old)) if old[i].startswith("## ")), len(old))
    released = old[rb:]
    if len(new) - (uh + 1) < len(released) or new[len(new) - len(released) :] != released:
        raise Fail(f"{CHANGELOG}: a released section changed")
    middle = new[uh + 1 : len(new) - len(released)]

    headings = [i for i, l in enumerate(middle) if l.startswith("## ")]
    if len(headings) != 1:
        raise Fail(f"{CHANGELOG}: expected one new '## [{version}] - YYYY-MM-DD' heading, found {len(headings)}")
    heading = middle[headings[0]].rstrip("\r")
    m = RELEASE_HEADING.fullmatch(heading)
    if not m or m.group(1) != version:
        raise Fail(f"{CHANGELOG}: the new heading {heading!r} is not '## [{version}] - YYYY-MM-DD'")
    try:
        datetime.date.fromisoformat(m.group(2))
    except ValueError:
        raise Fail(f"{CHANGELOG}: {m.group(2)} is not a date")
    if any(re.match(r"## \[" + re.escape(version) + r"\]", l) for l in old):
        raise Fail(f"{CHANGELOG} already has a section for {version}")

    before = blocks(old[ub + 1 : rb], "Unreleased")
    still = blocks(middle[: headings[0]], "Unreleased")
    moved = blocks(middle[headings[0] + 1 :], version)
    if not moved:
        raise Fail(f"{CHANGELOG}: the {version} section has no entries")
    if collections.Counter(before) != collections.Counter(still + moved):
        raise Fail(f"{CHANGELOG}: the entries under {version} and Unreleased are not the Unreleased entries of {base}")


def check(base, head):
    errors = []
    raw = git("diff", "-z", "--no-renames", "--name-only", base, head)
    changed = [p.decode("utf-8", "surrogateescape") for p in raw.split(b"\0") if p]
    print("Changed files:")
    for f in changed:
        print(f"  {f!r}")
    errors += [f"{f!r} may not change in a release PR" for f in changed if f not in ALLOWED]

    for path in ALLOWED:
        try:
            b, h = tree_entry(base, path), tree_entry(head, path)
        except Fail as e:
            errors.append(str(e))
            continue
        if b != h:
            errors.append(f"{path}: mode or type changed from {' '.join(b)} to {' '.join(h)}")
        if h[1] != "blob":
            errors.append(f"{path} is a {h[1]}, not a file")

    try:
        old, old_rest = versions(base)
        new, new_rest = versions(head)
    except Fail as e:
        return errors + [str(e)]
    for path in new:
        if canonical(old_rest[path]) != canonical(new_rest[path]):
            errors.append(f"{path} changed beyond its version")
        print(f"{path}: {', '.join(old[path])} -> {', '.join(new[path])}")

    new_versions = sorted({v for vs in new.values() for v in vs})
    old_versions = sorted({v for vs in old.values() for v in vs})
    if len(new_versions) != 1:
        return errors + [f"the version files disagree: {', '.join(new_versions)}"]
    version = new_versions[0]
    try:
        key = semver_key(version)
        for v in old_versions:
            if key <= semver_key(v):
                errors.append(f"{version} is not greater than {v}")
    except Fail as e:
        errors.append(str(e))

    try:
        check_changelog(base, head, version)
    except Fail as e:
        errors.append(str(e))
    return errors


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    base, head = sys.argv[1:3]
    try:
        errors = check(base, head)
    except Fail as e:
        errors = [str(e)]
    except subprocess.CalledProcessError as e:
        errors = [f"{' '.join(e.cmd)} failed: {e.stderr.decode(errors='replace').strip()}"]
    for e in errors:
        print(f"::error::{e}")
    if errors:
        sys.exit(1)
    print("Only the version numbers and the changelog changed.")


if __name__ == "__main__":
    main()
