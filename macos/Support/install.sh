#!/bin/bash
# RunDev.app installer and in-app updater, bundled as Contents/Resources/install.sh.
# Verifies the archive and the new bundle before anything from it runs, stops the daemon, swaps the app,
# links the CLI, points the login unit at the bundled rundev, starts the daemon, opens the app. When the
# new daemon does not come up, the old app and its login unit are put back. The privileged helper is not
# touched: `rundev setup` updates it when its version changes, and the app asks for that.
#   install.sh --zip <RunDev-x.y.z.zip> [--sha256 <hex>] [--root <dir>]
# --sha256 is the archive's line in the release's SHA256SUMS; it is required unless RUNDEV_NO_SYSTEM=1.
# --root defaults to /Applications (or ~/Applications when /Applications is not writable).
# With RUNDEV_NO_SYSTEM=1 nothing outside --root and RUNDEV_HOME changes (no launchctl, no PATH link, no open).
set -euo pipefail

fail() { echo "install: $*" >&2; exit 1; }

zip="" root="" sha256=""
while (($#)); do
  case $1 in
    --zip) zip=$2; shift ;;
    --sha256) sha256=$2; shift ;;
    --root) root=$2; shift ;;
    *) fail "usage: install.sh --zip <RunDev-x.y.z.zip> [--sha256 <hex>] [--root <dir>]" ;;
  esac
  shift
done
[[ -f $zip ]] || fail "no zip at $zip"
if [[ -z $root ]]; then
  root=/Applications
  [[ -w $root ]] || root=$HOME/Applications
fi
mkdir -p "$root"
home=${RUNDEV_HOME:-$HOME/Library/Application Support/rundev}
system=1
[[ ${RUNDEV_NO_SYSTEM:-} == 1 ]] && system=0
app=$root/RunDev.app

# 0. Nothing from the archive runs before it is checked (review C8): the checksum of the archive, then the
#    signature of the bundle, then the signing certificate against the installed app's.
if [[ -n $sha256 ]]; then
  [[ $(/usr/bin/shasum -a 256 "$zip" | cut -d' ' -f1) == "$sha256" ]] || fail "$zip does not match its SHA256SUMS line"
elif ((system)); then
  fail "an update needs --sha256 from the release's SHA256SUMS"
fi
staged=$(mktemp -d "$root/.RunDev-update.XXXXXX")
trap 'rm -rf "$staged"' EXIT
/usr/bin/ditto -x -k "$zip" "$staged"
new_app=$staged/RunDev.app
rundev=$new_app/Contents/Resources/rundev
[[ -x $rundev && -x $new_app/Contents/MacOS/RunDev && ! -L $rundev ]] || fail "$zip does not hold RunDev.app"
/usr/bin/codesign --verify --deep --strict "$new_app" 2>/dev/null || fail "the new RunDev.app is not validly signed"
leaf() { # the SHA-256 of a bundle's signing certificate, empty for an ad hoc signature
  local dir
  dir=$(mktemp -d "$staged/cert.XXXXXX")
  (cd "$dir" && /usr/bin/codesign -d --extract-certificates "$1" >/dev/null 2>&1) || true
  [[ -f $dir/codesign0 ]] && /usr/bin/shasum -a 256 "$dir/codesign0" | cut -d' ' -f1
  return 0
}
if [[ -d $app ]]; then
  installed=""
  # An ad hoc or unsigned installed app has no certificate to match; any other must yield one, or the update
  # fails rather than skipping the check (fix review, C8).
  if ! /usr/bin/codesign -dv "$app" 2>&1 | grep -qE 'Signature=adhoc|not signed at all'; then
    installed=$(leaf "$app")
    [[ -n $installed ]] || fail "cannot read the installed RunDev.app's signing certificate"
  fi
  [[ -z $installed || $installed == "$(leaf "$new_app")" ]] || fail "the new RunDev.app is signed by another certificate"
fi
"$rundev" contract >/dev/null || fail "the bundled rundev does not run"

# 1. Stop the running daemon (and the app), so nothing runs from the bundle being replaced.
if ((system)); then
  /bin/launchctl bootout "gui/$(id -u)/dev.run.rundev" 2>/dev/null || true
  /usr/bin/pkill -x RunDev 2>/dev/null || true
fi
old_pid=$(tr -dc '0-9' < "$home/daemon.lock" 2>/dev/null || true)
if [[ -n $old_pid ]] && kill -0 "$old_pid" 2>/dev/null \
    && [[ $(/bin/ps -o command= -p "$old_pid") == *"rundev daemon"* ]]; then
  kill -TERM "$old_pid" 2>/dev/null || true
  for _ in $(seq 1 100); do kill -0 "$old_pid" 2>/dev/null || break; /bin/sleep 0.05; done
  kill -KILL "$old_pid" 2>/dev/null || true
fi

start_daemon() { # <rundev>: the login unit on a real system, else a detached daemon
  if ((system)); then
    "$1" login-unit >/dev/null
  else
    # Its own session: the caller's process group may be killed when this script returns.
    /usr/bin/perl -e 'use POSIX; POSIX::setsid(); exec @ARGV or die' "$1" daemon </dev/null >/dev/null 2>&1 &
  fi
}

# 2. Swap the app. The old one stays in the staging folder until the new daemon is up. From here on, any failure
#    (a link, the login unit, the readiness wait) puts it back before the staging folder goes (review C32).
backup=$staged/RunDev-old.app
restore() {
  ((system)) && /bin/launchctl bootout "gui/$(id -u)/dev.run.rundev" 2>/dev/null || true
  rm -rf "$app"
  mv "$backup" "$app" && start_daemon "$app/Contents/Resources/rundev" || true
  echo "install: the previous RunDev.app is back" >&2
}
trap 'status=$?; if ((status != 0)) && [[ -e $backup ]]; then restore; fi; rm -rf "$staged"' EXIT
[[ -e $app ]] && mv "$app" "$backup"
mv "$new_app" "$app"
rundev=$app/Contents/Resources/rundev

# 3. The CLI on the PATH and the daemon at login both point into the bundle.
if ((system)); then
  mkdir -p "$HOME/.local/bin"
  ln -sf "$rundev" "$HOME/.local/bin/rundev"
  ln -sf "$rundev" "$HOME/.local/bin/run.dev"
fi
start_daemon "$rundev"

# 4. Wait until the new daemon holds the lock and its socket.
for _ in $(seq 1 200); do
  pid=$(tr -dc '0-9' < "$home/daemon.lock" 2>/dev/null || true)
  if [[ -n $pid && $pid != "$old_pid" ]] && kill -0 "$pid" 2>/dev/null && [[ -S $home/rundev.sock ]]; then
    ((system)) && /usr/bin/open "$app"
    echo "install: RunDev.app $(/usr/bin/defaults read "$app/Contents/Info" CFBundleShortVersionString 2>/dev/null) in $root"
    exit 0
  fi
  /bin/sleep 0.05
done

fail "the new daemon did not start (see $home/daemon.log)"
