#!/bin/bash
# usage: check-minos.sh MIN PATH...
# Prints the minimum macOS (minos) of every Mach-O file under PATH and fails if one
# has none or needs a newer macOS than MIN.
set -euo pipefail

min=$1
shift

ver() { awk -F. '{ printf "%d%03d%03d\n", $1, $2, $3 }' <<<"$1"; }

list=$(mktemp)
sorted=$(mktemp)
trap 'rm -f "$list" "$sorted"' EXIT
find "$@" -type f -print0 >"$list" || { echo "::error::find failed in $*"; exit 1; }
sort -z "$list" >"$sorted"

count=0
fail=0
while IFS= read -r -d '' f; do
  if [ ! -r "$f" ]; then
    echo "::error::$f cannot be read"
    exit 1
  fi
  kind=$(file -b "$f") || { echo "::error::file failed on $f"; exit 1; }
  case "$kind" in
    "cannot open"* | *"(No such file"* | *"Permission denied"*)
      echo "::error::file could not read $f: $kind"
      exit 1
      ;;
    Mach-O*) ;;
    *) continue ;;
  esac
  count=$((count + 1))
  found=$(otool -l "$f" | awk '
    $1 == "cmd" { cmd = $2 }
    cmd == "LC_BUILD_VERSION" && $1 == "minos" { print $2 }
    cmd == "LC_VERSION_MIN_MACOSX" && $1 == "version" { print $2 }
  ' | sort -u) || { echo "::error::otool failed on $f"; exit 1; }
  if [ -z "$found" ]; then
    printf '%-8s %s\n' "none" "$f"
    echo "::error::$f has no minimum macOS version"
    fail=1
    continue
  fi
  for v in $found; do
    printf '%-8s %s\n' "$v" "$f"
    if [ "$(ver "$v")" -gt "$(ver "$min")" ]; then
      echo "::error::$f needs macOS $v, the app declares $min"
      fail=1
    fi
  done
done <"$sorted"

if [ "$count" -eq 0 ]; then
  echo "::error::no Mach-O files found in $*"
  exit 1
fi
echo "$count Mach-O files checked against macOS $min"
exit "$fail"
