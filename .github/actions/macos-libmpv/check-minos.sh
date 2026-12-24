#!/bin/bash
# usage: check-minos.sh MIN PATH...
# Prints the minimum macOS (minos) of every Mach-O file under PATH and fails if one
# has none or needs a newer macOS than MIN.
set -euo pipefail

min=$1
shift

ver() { awk -F. '{ printf "%d%03d%03d\n", $1, $2, $3 }' <<<"$1"; }

count=0
fail=0
while IFS= read -r -d '' f; do
  file -b "$f" | grep -q '^Mach-O' || continue
  count=$((count + 1))
  found=$(otool -l "$f" | awk '
    $1 == "cmd" { cmd = $2 }
    cmd == "LC_BUILD_VERSION" && $1 == "minos" { print $2 }
    cmd == "LC_VERSION_MIN_MACOSX" && $1 == "version" { print $2 }
  ' | sort -u)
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
done < <(find "$@" -type f -print0 | sort -z)

if [ "$count" -eq 0 ]; then
  echo "::error::no Mach-O files found in $*"
  exit 1
fi
echo "$count Mach-O files checked against macOS $min"
exit "$fail"
