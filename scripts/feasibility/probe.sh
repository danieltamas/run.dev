#!/bin/bash
# U0 feasibility probe. Runs inside a launchd job in the user's GUI session, the
# same context as the future `rundev daemon` LaunchAgent. Prints no secret value:
# the Cloak check records only the exit code and the number of keys.
#   probe.sh <result file> <cloak-protected project dir>
out=$1
project=$2

{
  echo "## context"
  echo "uid=$(id -u) manager=$(launchctl managername) PATH=$PATH"
  tty 2>&1 | sed 's/^/tty: /'

  echo "## cloak export"
  cloak_bin=$HOME/.cargo/bin/cloak
  vars=$(cd "$project" && "$cloak_bin" export 2>"$out.cloak-stderr")
  rc=$?
  keys=$(printf '%s' "$vars" | /usr/local/bin/jq 'length' 2>/dev/null || echo unparsed)
  unset vars
  echo "exit=$rc keys=$keys"
  # The banner fills the start of stderr; the error is in the last lines.
  echo "stderr (last 5 lines):"
  tail -n 5 "$out.cloak-stderr"
  echo "TMPDIR=${TMPDIR:-unset}"
  ls -l "${TMPDIR:-/tmp}/cloak-touchid" /tmp/cloak-touchid 2>&1
  echo "swiftc: $(command -v swiftc || echo missing)"
  rm -f "$out.cloak-stderr"

  echo "## sudo -n (lists the allowed rules, runs nothing)"
  sudo -n -l 2>&1 | sed -n '/may run/,$p'
  echo "exit=${PIPESTATUS[0]}"

  echo "## sudo -n helper check (runs nothing)"
  sudo -n -l /usr/local/bin/rundev-hosts-helper 2>&1
  echo "exit=$?"

  echo "## done"
} >"$out" 2>&1
