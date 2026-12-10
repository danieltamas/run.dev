#!/usr/bin/env bash
# Helpers only. Unit scripts source the unmodified lib.sh first.
support="$ACCEPTANCE_REPO/tests/acceptance/support.py"

binary_path() {
  local name=$1 key fallback value
  case "$name" in
    rundev) key=RUNDEV_BIN; fallback=target/debug/rundev ;;
    rundev-probe) key=RUNDEV_PROBE_BIN; fallback=target/debug/rundev-probe ;;
    RunDev) key=RUNDEV_APP_BIN; fallback=macos/.build/debug/RunDev ;;
    *) fail "unknown binary: $name" ;;
  esac
  value=${!key:-$fallback}
  [[ $value == /* ]] || value="$ACCEPTANCE_REPO/$value"
  [[ -x $value ]] || fail "$name not built: $value"
  printf '%s\n' "$value"
}

safe_contract() {
  export PATH=/usr/bin:/bin
  export RUNDEV_NO_SYSTEM=1 RUNDEV_HTTP_PORT=0 RUNDEV_HTTPS_PORT=0 RUNDEV_AUTOSTART=0
  export RUNDEV_TEST_HOOKS=1 RUNDEV_TOOL_DIRS="$TEST_TMP/tools"
  mkdir -p "$RUNDEV_TOOL_DIRS"
  export RUNDEV_ACTION_LOG="$TEST_TMP/actions.jsonl"
  cleanup_pids=()
  trap 'cleanup_children' EXIT
  trap 'exit 1' INT TERM
  local binary
  binary=$(binary_path rundev) || fail "rundev not built"
  acc_run "$binary" contract > "$TEST_TMP/contract.json" || fail "rundev contract failed; no other command was sent"
  python3 "$support" contract "$TEST_TMP/contract.json" || fail "unsafe rundev contract"
}

cleanup_children() {
  local pid
  for pid in ${cleanup_pids[@]+"${cleanup_pids[@]}"}; do
    kill -TERM -- "-$pid" 2>/dev/null || true
    kill -TERM "$pid" 2>/dev/null || true
    kill -KILL -- "-$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
}

acc_run() { python3 "$support" run "$@"; }

start_peer() {
  python3 "$support" peer "$TEST_TMP/peer.json" > "$TEST_TMP/peer.out" 2> "$TEST_TMP/peer.err" &
  PEER_PID=$!
  cleanup_pids+=("$PEER_PID")
  python3 "$support" wait-file "$RUNDEV_HOME/rundev.sock" || fail "protocol peer did not start"
}

need_checkout() {
  local variable=$1 value=${!1:-}
  [[ -n $value ]] || fail "$variable is unset"
  [[ -d $value ]] || fail "$variable is not a directory: $value"
}
