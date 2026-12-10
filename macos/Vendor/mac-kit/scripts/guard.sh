#!/bin/bash
# Run the UI guards on an app's source folder: scripts/guard.sh <folder>.
# Builds the guard command once per guard source version into a cache, so a run takes well under a
# second after the first. Exit 0 clean, 1 on violations, 2 on a usage or build error.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
kit=$(dirname "$here")
[[ $# -eq 1 && -d $1 ]] || { echo "usage: guard.sh <source folder>" >&2; exit 2; }

sources=("$kit/Sources/KitGuards/GuardScanner.swift" "$here/guard/main.swift")
key=$(cat "${sources[@]}" | shasum -a 256 | cut -c1-16)
cache=${MAC_KIT_GUARD_CACHE:-${TMPDIR:-/tmp}/mac-kit-guard}
bin=$cache/guard-$key

if [[ ! -x $bin ]]; then
  mkdir -p "$cache"
  staged=$(mktemp "$cache/build.XXXXXX")
  # Build to a staged file and rename, so two runs at once never execute a half-written binary.
  swiftc -Onone -module-cache-path "$cache/modules" -o "$staged" "${sources[@]}" >&2 || { rm -f "$staged"; exit 2; }
  mv -f "$staged" "$bin"
fi
exec "$bin" "$1"
