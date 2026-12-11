#!/bin/bash
# Regenerates every README and homepage image from renders of the built app and TUI (U13), so no image is
# edited by hand: docs/media/app (RunDev --render-screenshots) and docs/media/tui (rundev render-tui).
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
media=$repo/docs/media
home=$(mktemp -d "${TMPDIR:-/tmp}/rundev-media.XXXXXX")
trap 'rm -rf "$home"' EXIT
export RUNDEV_HOME=$home/config RUNDEV_NO_SYSTEM=1 RUNDEV_AUTOSTART=0

cargo build --bin rundev --manifest-path "$repo/Cargo.toml" >&2
swift build --product RunDev --package-path "$repo/macos" >&2
app=$(swift build --product RunDev --package-path "$repo/macos" --show-bin-path)/RunDev

rm -rf "$media/tui" "$media/app"
"$repo/target/debug/rundev" render-tui "$media/tui"
"$app" --render-screenshots "$home/renders" --all-looks
mkdir -p "$media/app"
# Only the shots the README and the homepage use; the test re-renders and matches bytes.
for shot in rundev/panel-services.png rundev/panel-domains.png rundev/panel-logs.png rundev/panel-deploys.png solidGlassLight/panel-services.png rundev/settings-projects.png; do
  cp "$home/renders/$shot" "$media/app/$(echo "$shot" | tr / -)"
done
echo "rendered into $media"
