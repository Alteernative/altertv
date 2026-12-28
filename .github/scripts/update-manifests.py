import datetime
import json
import re
import sys
import urllib.request
from pathlib import Path

REPO = "Alteernative/altertv"
BRIDGE = "0.6.9"
OLDEST_MACOS = "11.0"
FILES = {
    "windows-x86_64": "AlterTV_{v}_x64-setup.exe",
    "darwin-aarch64": "AlterTV-{v}-macos-arm64.app.tar.gz",
}


def numbers(version):
    return tuple(int(n) for n in version.split("."))


def minimum_macos():
    return json.loads(Path("app/src-tauri/tauri.macos.conf.json").read_text(encoding="utf-8"))["bundle"]["macOS"]["minimumSystemVersion"]


def check(version, minimum):
    if numbers(version) < numbers(BRIDGE):
        sys.exit(f"::error::{version} is older than {BRIDGE}, the first version that reads update.json")
    if version == BRIDGE and numbers(minimum) > numbers(OLDEST_MACOS):
        sys.exit(f"::error::{BRIDGE} must still run on macOS {OLDEST_MACOS}: older versions update to it without checking the system")


def changelog(version):
    log = Path("CHANGELOG.md").read_text(encoding="utf-8").replace("\r\n", "\n")
    return re.search(r"^## \[" + re.escape(version) + r"\][^\n]*\n(.*?)(?=^## \[|\Z)", log, re.S | re.M).group(1).strip()


def manifest(version, notes, dist):
    base = f"https://github.com/{REPO}/releases/download/v{version}/"
    names = {target: name.format(v=version) for target, name in FILES.items()}
    return {
        "version": version,
        "notes": notes,
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": {
            target: {"signature": (dist / f"{name}.sig").read_text(encoding="utf-8").strip(), "url": base + name}
            for target, name in names.items()
        },
    }


def bridge_manifest():
    with urllib.request.urlopen(f"https://github.com/{REPO}/releases/download/v{BRIDGE}/latest.json", timeout=60) as r:
        old = json.load(r)
    if old["version"] != BRIDGE or set(old["platforms"]) != set(FILES):
        sys.exit(f"::error::latest.json of v{BRIDGE} is not the {BRIDGE} manifest")
    return old


def main():
    mode, version = sys.argv[1:3]
    minimum = minimum_macos()
    check(version, minimum)
    if mode == "check":
        return
    dist = Path("dist")
    notes = changelog(version)
    (dist / "notes.md").write_text(notes + "\n", encoding="utf-8")
    new = manifest(version, notes, dist)
    old = new if version == BRIDGE else bridge_manifest()
    for name, content in {"update.json": {**new, "minimum_macos": minimum}, "latest.json": old}.items():
        (dist / name).write_text(json.dumps(content, indent=2), encoding="utf-8")
        print(name, content["version"], content.get("minimum_macos", ""))


main()
