#!/bin/bash
# Runs probe.sh as a temporary launchd job in the GUI session, waits for it, then
# removes the job. Nothing stays registered after it ends.
#   run.sh <cloak-protected project dir> <result file>
set -euo pipefail

project=$1
out=$2
label=ro.danieltamas.rundev.feasibility
here=$(cd "$(dirname "$0")" && pwd)
plist=$(mktemp -d)/$label.plist

cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array>
    <string>/bin/bash</string><string>$here/probe.sh</string><string>$out</string><string>$project</string>
  </array>
  <key>RunAtLoad</key><true/>
</dict></plist>
EOF

rm -f "$out"
trap 'launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true; rm -f "$plist"' EXIT
launchctl bootstrap "gui/$(id -u)" "$plist"

# Wait up to 120 s: the Cloak check can wait on a Touch ID or password prompt.
for _ in $(seq 120); do
  grep -q '^## done' "$out" 2>/dev/null && break
  sleep 1
done
cat "$out" 2>/dev/null || echo "no result: the job did not write $out"
