#!/bin/bash
# Renders the brand images from code (RunDev --render-icon): Brand/AppIcon.icns, the menu bar glyph, and the
# 256 px registry icon and 128 px thumb. Run after changing macos/Sources/RunDev/Store/IconRender.swift.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
swift build --product RunDev --package-path "$repo/macos" >&2
render=$(swift build --product RunDev --package-path "$repo/macos" --show-bin-path)/RunDev
brand=$repo/Brand
set_dir=$(mktemp -d "${TMPDIR:-/tmp}/rundev-icons.XXXXXX")/AppIcon.iconset
trap 'rm -rf "$(dirname "$set_dir")"' EXIT
mkdir -p "$set_dir" "$brand"

for size in 16 32 128 256 512; do
  "$render" --render-icon "$set_dir/icon_${size}x${size}.png" "$size"
  "$render" --render-icon "$set_dir/icon_${size}x${size}@2x.png" $((size * 2))
done
/usr/bin/iconutil -c icns "$set_dir" -o "$brand/AppIcon.icns"
"$render" --render-icon "$brand/icon-1024.png" 1024
"$render" --render-icon "$brand/rundev-2.png" 256
"$render" --render-icon "$brand/thumb.png" 128
"$render" --render-icon "$brand/glyph-36.png" 36 --glyph
echo "rendered into $brand"
