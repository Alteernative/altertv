#!/usr/bin/env python3
"""Pinned Homebrew bottles for the macOS libmpv bundle.

  bottles.py lock                 resolve mpv from the Homebrew API, write bottles.lock
  bottles.py verify               check that every SHA-256 in bottles.lock is the one the
                                  formula declares at the locked homebrew-core commit
  bottles.py fetch DIR            download every locked bottle into DIR, check its SHA-256
  bottles.py bundle DIR OUT       copy libmpv, MoltenVK and the dylibs they load into OUT

bottles.lock pins one bottle tag, the homebrew-core commit the formulae came from, and
for each bottle its formula, version and SHA-256. The download URL is derived from the
formula name and the SHA-256, so a bottle cannot change without changing the lock.
`lock` runs the same check as `verify` before it writes the lock.
"""

import hashlib
import json
import os
import posixpath
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
LOCK = os.path.join(HERE, "bottles.lock")
TAG = "arm64_sequoia"
ROOTS = [("mpv", "lib/libmpv.2.dylib"), ("molten-vk", "lib/libMoltenVK.dylib")]
API = "https://formulae.brew.sh/api/formula/{}.json"
RAW = "https://raw.githubusercontent.com/Homebrew/homebrew-core/{}/{}"
GHCR_TOKEN = "QQ=="

LC_REQ_DYLD = 0x80000000
LC_LOAD_DYLIB = 0xC
LC_ID_DYLIB = 0xD
LC_LOAD_WEAK_DYLIB = 0x18 | LC_REQ_DYLD
LC_RPATH = 0x1C | LC_REQ_DYLD
LC_REEXPORT_DYLIB = 0x1F | LC_REQ_DYLD
LC_LAZY_LOAD_DYLIB = 0x20
LC_LOAD_UPWARD_DYLIB = 0x23 | LC_REQ_DYLD
LOADS = {LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB, LC_LAZY_LOAD_DYLIB, LC_LOAD_UPWARD_DYLIB}
MH_MAGIC_64 = 0xFEEDFACF
CPU_TYPE_ARM64 = 0x0100000C


def die(msg):
    print(f"::error::{msg}", flush=True)
    sys.exit(1)


def ghcr_url(name, sha):
    repo = name.replace("@", "/").replace("+", "x")
    return f"https://ghcr.io/v2/homebrew/core/{repo}/blobs/sha256:{sha}"


def download(url, dest):
    subprocess.run(
        ["curl", "-fsSL", "--retry", "3", "-H", f"Authorization: Bearer {GHCR_TOKEN}", "-o", dest, url],
        check=True,
    )


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def read_lock():
    meta, bottles = {}, []
    with open(LOCK, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            if line.startswith("#"):
                k, _, v = line[1:].strip().partition(" ")
                meta[k] = v.strip()
                continue
            name, version, sha = line.split()
            bottles.append((name, version, sha))
    if meta.get("tag") != TAG:
        die(f"bottles.lock is for {meta.get('tag')}, expected {TAG}")
    return meta, bottles


def formula_path(name):
    shard = "lib" if name.startswith("lib") else name[0]
    return f"Formula/{shard}/{name}.rb"


def verify(head, bottles):
    if not re.fullmatch(r"[0-9a-f]{40}", head or ""):
        die(f"bottles.lock has no homebrew-core commit: {head!r}")
    for name, version, sha in bottles:
        url = RAW.format(head, formula_path(name))
        with urllib.request.urlopen(url) as r:
            src = r.read().decode()
        block = re.search(r"^  bottle do\n(.*?)^  end\n", src, re.S | re.M)
        if block is None:
            die(f"{url} has no bottle block")
        shas = dict(re.findall(r"\b(\w+):\s*\"([0-9a-f]{64})\"", block.group(1)))
        want = shas.get(TAG) or shas.get("all")
        if want != sha:
            die(f"{name} {version}: bottles.lock has {sha}, {formula_path(name)} at {head[:12]} has {want}")
        print(f"{sha}  {name} {version}  {formula_path(name)}@{head[:12]}")


def bottle_file(directory, name, sha):
    return os.path.join(directory, f"{name}--{sha[:16]}.tar.gz")


class Macho:
    def __init__(self, data):
        magic = struct.unpack_from("<I", data, 0)[0]
        if magic != MH_MAGIC_64:
            raise ValueError("not a thin 64-bit little-endian Mach-O")
        cpu, _, _, ncmds = struct.unpack_from("<iiII", data, 4)
        if cpu != CPU_TYPE_ARM64:
            raise ValueError(f"cpu type {cpu:#x} is not arm64")
        self.id = None
        self.loads = []
        self.rpaths = []
        off = 32
        for _ in range(ncmds):
            cmd, size = struct.unpack_from("<II", data, off)
            if cmd in LOADS or cmd == LC_ID_DYLIB or cmd == LC_RPATH:
                str_off = struct.unpack_from("<I", data, off + 8)[0]
                raw = data[off + str_off : off + size]
                s = raw.split(b"\0", 1)[0].decode()
                if cmd == LC_ID_DYLIB:
                    self.id = s
                elif cmd == LC_RPATH:
                    self.rpaths.append(s)
                else:
                    self.loads.append(s)
            off += size


class Kegs:
    """The locked bottles, read from their tarballs as one virtual Homebrew prefix."""

    def __init__(self):
        self.members = {}
        self.kegs = {}

    def add(self, name, version, path):
        with tarfile.open(path) as t:
            for m in t.getmembers():
                parts = m.name.split("/")
                if len(parts) < 2 or parts[0] != name or parts[1] != version:
                    if m.name.rstrip("/") not in (name, f"{name}/{version}"):
                        die(f"{path}: unexpected member {m.name}")
                    continue
                full = "Cellar/" + m.name.rstrip("/")
                if m.issym():
                    self.members[full] = ("link", m.linkname)
                elif m.isfile():
                    self.members[full] = ("file", (path, m.name))
                elif m.isdir():
                    self.members[full] = ("dir", None)
        self.kegs[name] = f"Cellar/{name}/{version}"

    def resolve(self, path, depth=0):
        if depth > 40:
            die(f"symlink loop at {path}")
        parts = path.split("/")
        out = []
        for i, p in enumerate(parts):
            if p in ("", "."):
                continue
            if p == "..":
                if out:
                    out.pop()
                continue
            out.append(p)
            cur = "/".join(out)
            if len(out) == 2 and out[0] == "opt":
                keg = self.kegs.get(out[1])
                if keg is None:
                    return None
                return self.resolve("/".join([keg] + parts[i + 1 :]), depth + 1)
            kind = self.members.get(cur, (None, None))
            if kind[0] == "link":
                target = kind[1]
                base = "/".join(out[:-1])
                joined = target if target.startswith("/") else posixpath.join(base, target)
                return self.resolve("/".join([joined] + parts[i + 1 :]), depth + 1)
        cur = "/".join(out)
        return cur if self.members.get(cur, (None,))[0] == "file" else None

    def read(self, path):
        tar_path, member = self.members[path][1]
        with tarfile.open(tar_path) as t:
            return t.extractfile(member).read()

    def formula_of(self, path):
        return path.split("/")[1]


def expand(ref, loader_dir):
    if ref.startswith("@@HOMEBREW_PREFIX@@/"):
        return ref[len("@@HOMEBREW_PREFIX@@/") :]
    if ref.startswith("@@HOMEBREW_CELLAR@@/"):
        return "Cellar/" + ref[len("@@HOMEBREW_CELLAR@@/") :]
    if ref.startswith("/opt/homebrew/"):
        return ref[len("/opt/homebrew/") :]
    if ref.startswith("@loader_path/"):
        return posixpath.join(loader_dir, ref[len("@loader_path/") :])
    if ref == "@loader_path":
        return loader_dir
    return None


def is_system(ref):
    return ref.startswith("/usr/lib/") or ref.startswith("/System/Library/")


def walk(kegs):
    """Follow the load commands from the roots. Returns {real path: (macho, deps)}."""
    found = {}
    queue = []
    for name, rel in ROOTS:
        if name not in kegs.kegs:
            die(f"{name} is not in the lock")
        p = kegs.resolve(f"{kegs.kegs[name]}/{rel}")
        if p is None:
            die(f"{name} has no {rel}")
        queue.append(p)
    while queue:
        path = queue.pop()
        if path in found:
            continue
        try:
            macho = Macho(kegs.read(path))
        except ValueError as e:
            die(f"{path}: {e}")
        loader_dir = posixpath.dirname(path)
        rpaths = [expand(r, loader_dir) for r in macho.rpaths]
        deps = {}
        for ref in macho.loads:
            if is_system(ref):
                continue
            target = None
            if ref.startswith("@rpath/"):
                rest = ref[len("@rpath/") :]
                for rp in rpaths:
                    if rp is not None:
                        target = kegs.resolve(posixpath.join(rp, rest))
                        if target:
                            break
                if target is None:
                    target = kegs.resolve(posixpath.join(loader_dir, rest))
            else:
                exp = expand(ref, loader_dir)
                if exp is not None:
                    target = kegs.resolve(exp)
            if target is None:
                die(f"{path}: cannot resolve {ref} from the locked bottles")
            deps[ref] = target
            queue.append(target)
        found[path] = (macho, deps)
    return found


def bundle_names(kegs, found):
    names = {}
    for path, (macho, _) in found.items():
        name = posixpath.basename(macho.id) if macho.id else posixpath.basename(path)
        names[path] = name
    seen = {}
    for path, name in names.items():
        if name in seen:
            die(f"two libraries would be bundled as {name}: {seen[name]} and {path}")
        seen[name] = path
        if not name.endswith(".dylib"):
            die(f"{path} would be bundled as {name}, which the app bundle does not include")
    return names


def cmd_lock():
    def get(name):
        with urllib.request.urlopen(API.format(name)) as r:
            return json.load(r)

    formulae, heads = {}, set()

    def visit(name):
        if name in formulae:
            return
        d = get(name)
        formulae[name] = d
        heads.add(d["tap_git_head"])
        if d["ruby_source_path"] != formula_path(name):
            die(f"{name} is at {d['ruby_source_path']}, expected {formula_path(name)}")
        for dep in d["dependencies"]:
            visit(dep)

    for name, _ in ROOTS:
        visit(name)
    if len(heads) != 1:
        die(f"the API answered from several homebrew-core commits: {sorted(heads)}; run again")
    head = heads.pop()

    tmp = tempfile.mkdtemp()
    kegs = Kegs()
    shas = {}
    for name, d in sorted(formulae.items()):
        files = d["bottle"]["stable"]["files"]
        entry = files.get(TAG) or files.get("all")
        if entry is None:
            print(f"skip {name}: no {TAG} bottle")
            continue
        version = d["versions"]["stable"] + (f"_{d['revision']}" if d["revision"] else "")
        dest = bottle_file(tmp, name, entry["sha256"])
        download(ghcr_url(name, entry["sha256"]), dest)
        if sha256(dest) != entry["sha256"]:
            die(f"{name}: checksum mismatch")
        kegs.add(name, version, dest)
        shas[name] = (version, entry["sha256"])

    found = walk(kegs)
    bundle_names(kegs, found)
    used = sorted({kegs.formula_of(p) for p in found})
    verify(head, [(name, *shas[name]) for name in used])
    with open(LOCK, "w", encoding="utf-8", newline="\n") as f:
        f.write(f"# tag {TAG}\n# homebrew-core {head}\n")
        for name in used:
            f.write(f"{name} {shas[name][0]} {shas[name][1]}\n")
    for path in sorted(found, key=lambda p: posixpath.basename(p)):
        print(path)
    print(f"{len(used)} bottles, {len(found)} libraries, homebrew-core {head}")
    shutil.rmtree(tmp, ignore_errors=True)


def cmd_fetch(directory):
    meta, bottles = read_lock()
    os.makedirs(directory, exist_ok=True)
    print(f"homebrew-core {meta.get('homebrew-core')}, bottle tag {meta['tag']}")
    for name, version, sha in bottles:
        dest = bottle_file(directory, name, sha)
        if not (os.path.exists(dest) and sha256(dest) == sha):
            download(ghcr_url(name, sha), dest)
        got = sha256(dest)
        if got != sha:
            die(f"{name} {version}: SHA-256 {got}, expected {sha}")
        print(f"{sha}  {name} {version}")


def cmd_bundle(directory, out):
    _, bottles = read_lock()
    kegs = Kegs()
    for name, version, sha in bottles:
        path = bottle_file(directory, name, sha)
        if sha256(path) != sha:
            die(f"{name} {version}: checksum mismatch")
        kegs.add(name, version, path)
    found = walk(kegs)
    names = bundle_names(kegs, found)
    used = {kegs.formula_of(p) for p in found}
    unused = sorted(n for n, _, _ in bottles if n not in used)
    if unused:
        die(f"bottles.lock has bottles nothing loads: {' '.join(unused)}")

    os.makedirs(out, exist_ok=True)
    for path, (macho, deps) in sorted(found.items(), key=lambda kv: names[kv[0]]):
        dest = os.path.join(out, names[path])
        with open(dest, "wb") as f:
            f.write(kegs.read(path))
        os.chmod(dest, 0o644)
        subprocess.run(["codesign", "--remove-signature", dest], check=True)
        args = ["install_name_tool", "-id", f"@loader_path/{names[path]}"]
        for ref, target in deps.items():
            args += ["-change", ref, f"@loader_path/{names[target]}"]
        for rp in dict.fromkeys(macho.rpaths):
            args += ["-delete_rpath", rp]
        subprocess.run(args + [dest], check=True)
        print(f"{names[path]:<36} {path}")

    for name in os.listdir(out):
        if not name.endswith(".dylib"):
            continue
        with open(os.path.join(out, name), "rb") as f:
            m = Macho(f.read())
        for ref in m.loads + m.rpaths + [m.id or ""]:
            if not (is_system(ref) or ref.startswith("@loader_path/")):
                die(f"{name} still refers to {ref}")
            if ref.startswith("@loader_path/") and not os.path.exists(os.path.join(out, ref[13:])):
                die(f"{name} loads {ref}, which is not bundled")


def main():
    args = sys.argv[1:]
    if args == ["lock"]:
        cmd_lock()
    elif args == ["verify"]:
        meta, bottles = read_lock()
        verify(meta.get("homebrew-core"), bottles)
    elif len(args) == 2 and args[0] == "fetch":
        cmd_fetch(args[1])
    elif len(args) == 3 and args[0] == "bundle":
        cmd_bundle(args[1], args[2])
    else:
        die(__doc__)


if __name__ == "__main__":
    main()
