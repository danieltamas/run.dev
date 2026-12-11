#!/bin/bash
# Builds RunDev.app (the menu bar app with the rundev CLI and daemon inside) and packs it reproducibly
# (fixed order, dates and modes; no signing timestamp), so 2 builds of one commit give byte-identical zips.
#   scripts/bundle.sh [--adhoc] [--out <dir>] [--version <x.y.z>]
# Default (D6): signed with the self-signed "RunDev Local" identity (scripts/make-signing-identity.sh), whose
# SHA-1 must match the pin in macos/Support/toolchain. One stable identity keeps the user's macOS privacy
# grants across updates. --adhoc: ad hoc signature, for checks on any machine.
# Prints the zip path and writes SHA256SUMS beside it.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
out=$repo/dist version="" adhoc=0
while (($#)); do
  case $1 in
    --adhoc) adhoc=1 ;;
    --out) out=$2; shift ;;
    --version) version=$2; shift ;;
    *) echo "usage: bundle.sh [--adhoc] [--out <dir>] [--version <x.y.z>]" >&2; exit 2 ;;
  esac
  shift
done
identity=-
if ((!adhoc)); then
  identity="RunDev Local"
  pin=$(awk '$1 == "signing-certificate" { print $2 }' "$repo/macos/Support/toolchain" 2>/dev/null)
  [[ $pin =~ ^[0-9A-F]{40}$ ]] || { echo "bundle.sh: no signing-certificate pin in macos/Support/toolchain" >&2; exit 2; }
  found=$(/usr/bin/security find-certificate -c "$identity" -Z 2>/dev/null | awk '/SHA-1/ { print $NF }')
  [[ $found == "$pin" ]] || { echo "bundle.sh: \"$identity\" is ${found:-missing}, the pin is $pin; run scripts/make-signing-identity.sh or restore the .p12 backup" >&2; exit 2; }
fi
[[ -n $version ]] || version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -1)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "bundle.sh: bad version $version" >&2; exit 2; }
mkdir -p "$out"

cargo build --release --locked --bin rundev --manifest-path "$repo/Cargo.toml" >&2
swift build -c release --product RunDev --package-path "$repo/macos" >&2
swift_bin=$(swift build -c release --product RunDev --package-path "$repo/macos" --show-bin-path)

stage=$(mktemp -d "${TMPDIR:-/tmp}/rundev-bundle.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app=$stage/RunDev.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$swift_bin/RunDev" "$app/Contents/MacOS/RunDev"
cp "$repo/target/release/rundev" "$app/Contents/Resources/rundev"
cp "$repo/macos/Support/install.sh" "$app/Contents/Resources/install.sh"
cp "$repo/Brand/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# Settings > More apps: the registry snapshot (scripts/registry-snapshot.sh), full on first launch and offline.
cp -R "$repo/macos/Support/Registry" "$app/Contents/Resources/"
sed -e "s/__VERSION__/$version/g" -e "s/__SOURCE__/zip/" "$repo/macos/Support/Info.plist" > "$app/Contents/Info.plist"
chmod 755 "$app/Contents/MacOS/RunDev" "$app/Contents/Resources/rundev" "$app/Contents/Resources/install.sh"
chmod 644 "$app/Contents/Info.plist" "$app/Contents/Resources/AppIcon.icns"

# Inner binary first, then the bundle; no timestamp keeps the signature reproducible.
/usr/bin/codesign --force --sign "$identity" --timestamp=none "$app/Contents/Resources/rundev"
/usr/bin/codesign --force --sign "$identity" --timestamp=none "$app"

zip=$out/RunDev-$version.zip
/usr/bin/python3 -I "$repo/scripts/lib/repro_zip.py" "$stage" RunDev.app "$zip"
(cd "$out" && /usr/bin/shasum -a 256 "$(basename "$zip")" > SHA256SUMS)
echo "$zip"
