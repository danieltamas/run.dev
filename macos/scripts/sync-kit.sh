#!/bin/bash
# Copy the house kit into this app: a mac-kit checkout -> macos/Vendor/mac-kit. mac-kit is the source of
# truth; the app builds on the copy and never fetches the kit. Never edit the copy: change mac-kit, then sync.
#   sync-kit.sh            copy from MAC_KIT_PATH, else ~/Sites/mac-kit
#   sync-kit.sh --check    exit 1 when the copy differs from that checkout (skipped when it is absent)
set -euo pipefail
app=$(cd "$(dirname "$0")/.." && pwd -P)
source_dir=${MAC_KIT_PATH:-$HOME/Sites/mac-kit}
vendored=$app/Vendor/mac-kit
# The package and its guard tool; the kit's own tests and fixtures stay in mac-kit.
parts=(Package.swift LICENSE Sources scripts/guard.sh scripts/guard)

[[ -f $source_dir/Package.swift ]] || {
  [[ ${1:-} == --check ]] && { echo "sync-kit: no mac-kit checkout at $source_dir; check skipped"; exit 0; }
  echo "sync-kit: no mac-kit checkout at $source_dir (set MAC_KIT_PATH)" >&2; exit 2
}

if [[ ${1:-} == --check ]]; then
  for part in "${parts[@]}"; do
    diff -rq "$source_dir/$part" "$vendored/$part" >/dev/null 2>&1 \
      || { echo "sync-kit: Vendor/mac-kit/$part differs from $source_dir" >&2; exit 1; }
  done
  exit 0
fi

mkdir -p "$app/Vendor"
staged=$(mktemp -d "$app/Vendor/.mac-kit.XXXXXX")
for part in "${parts[@]}"; do
  mkdir -p "$staged/$(dirname "$part")"
  cp -R "$source_dir/$part" "$staged/$part"
done
revision=$(git -C "$source_dir" rev-parse --short HEAD 2>/dev/null || echo "uncommitted")
echo "mac-kit $revision; copied by macos/scripts/sync-kit.sh. Edit mac-kit, not this copy." > "$staged/VENDORED"
rm -rf "$vendored"
mv "$staged" "$vendored"
echo "sync-kit: Vendor/mac-kit is mac-kit $revision"
