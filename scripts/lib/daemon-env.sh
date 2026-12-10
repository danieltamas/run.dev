#!/usr/bin/env bash
# Shared by scripts/e2e.sh and scripts/perf.sh: a throwaway daemon on a temp home, per
# docs/PROTOCOL.md "Test contract". Never touches the owner's config, ports 1111/1112 or /etc/hosts.
# Source it, then call de_setup; de_teardown runs on exit.

de_repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
RUNDEV_BIN=${RUNDEV_BIN:-$de_repo/target/debug/rundev}
RUNDEV_PROBE_BIN=${RUNDEV_PROBE_BIN:-$de_repo/target/debug/rundev-probe}
RUNDEV_APP_BIN=${RUNDEV_APP_BIN:-$de_repo/macos/.build/debug/RunDev}
de_pids=()

de_die() { echo "${DE_NAME:-daemon-env}: $*" >&2; exit 1; }
de_now_ms() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'; }

de_free_port() {
  python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}

# The 0.3.x binary ignores every seam and acts on the real machine: refuse anything without the contract.
de_require_contract() {
  [[ -x $RUNDEV_BIN ]] || de_die "rundev not built: $RUNDEV_BIN"
  [[ -x $RUNDEV_PROBE_BIN ]] || de_die "rundev-probe not built: $RUNDEV_PROBE_BIN"
  local out
  out=$(env -i PATH=/usr/bin:/bin HOME=/nonexistent "$RUNDEV_BIN" contract 2>/dev/null) || de_die "rundev has no test contract (0.3.x binary?)"
  [[ $(jq -c '{p: .protocol.major, t: .test_contract}' <<< "$out" 2>/dev/null) == '{"p":1,"t":1}' ]] \
    || de_die "rundev contract printed an unexpected value: $out"
}

de_setup() {
  de_require_contract
  DE_TMP=$(mktemp -d "${TMPDIR:-/tmp}/rundev-de.XXXXXX")
  export HOME=$DE_TMP/home RUNDEV_HOME=$DE_TMP/rundev RUNDEV_NO_SYSTEM=1 RUNDEV_AUTOSTART=0
  export RUNDEV_HTTP_PORT=0 RUNDEV_HTTPS_PORT=0
  mkdir -p "$HOME" "$RUNDEV_HOME/projects"
  trap de_teardown EXIT
}

de_teardown() {
  local pid
  for pid in ${de_pids[@]+"${de_pids[@]}"}; do kill -TERM -- "-$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null; done
  for pid in ${de_pids[@]+"${de_pids[@]}"}; do wait "$pid" 2>/dev/null; done
  [[ -n ${DE_TMP:-} ]] && rm -rf "$DE_TMP"
}

# Run a command in the background in its own process group, remember it for teardown, and set
# DE_LAST_PID. Not for use inside $(...): the subshell would lose the pid list.
de_spawn() { set -m; "$@" & DE_LAST_PID=$!; set +m; de_pids+=("$DE_LAST_PID"); }

# de_project <name> <service count>: a project of N static HTTP services on free ports.
de_project() {
  local name=$1 n=$2 i port dir
  dir=$DE_TMP/src/$name; mkdir -p "$dir"
  {
    echo "name: $name"; echo "domain: $name.local"; echo "services:"
    for ((i = 1; i <= n; i++)); do
      port=$(de_free_port)
      echo "  s$i:"; echo "    path: $dir"; echo "    command: python3 -m http.server $port --bind 127.0.0.1"
      echo "    port: $port"; echo "    subdomain: s$i"
    done
  } > "$RUNDEV_HOME/projects/$name.yaml"
}

# de_deploy_project <name>: a git repo with a bare remote, on main, clean, and a deploy step `true`.
de_deploy_project() {
  local name=$1 dir=$DE_TMP/src/$1 remote=$DE_TMP/remote/$1.git port
  mkdir -p "$dir" "$(dirname "$remote")"
  git init -q --bare "$remote"
  git -C "$dir" init -q -b main && git -C "$dir" remote add origin "$remote"
  echo "$name" > "$dir/README"
  git -C "$dir" -c user.name=demo -c user.email=demo@example.invalid add README
  git -C "$dir" -c user.name=demo -c user.email=demo@example.invalid commit -q -m init
  git -C "$dir" push -q origin main
  port=$(de_free_port)
  cat > "$RUNDEV_HOME/projects/$name.yaml" <<EOF
name: $name
domain: $name.local
services:
  web:
    path: $dir
    command: python3 -m http.server $port --bind 127.0.0.1
    port: $port
deploy:
  branch: main
  env: none
  steps:
    - argv: ["true"]
      timeout_s: 30
EOF
}

de_start_daemon() {
  de_spawn "$RUNDEV_BIN" daemon; DE_DAEMON_PID=$DE_LAST_PID
  local deadline=$(($(de_now_ms) + 10000))
  until "$RUNDEV_PROBE_BIN" hello >/dev/null 2>&1; do
    (($(de_now_ms) < deadline)) || de_die "the daemon did not answer within 10 s"
    kill -0 "$DE_DAEMON_PID" 2>/dev/null || de_die "the daemon exited at start"
    /bin/sleep 0.05
  done
}

# de_request <client> <json>: one request through rundev-probe; prints the reply.
de_request() { "$RUNDEV_PROBE_BIN" --client "$1" request "$2"; }

de_snapshot() { de_request "${1:-probe}" '{"type":"get_snapshot"}'; }

# de_wait_for <file> <jq filter> [timeout ms]: wait until a line of a watch log matches the filter.
de_wait_for() {
  local file=$1 filter=$2 deadline=$(($(de_now_ms) + ${3:-10000}))
  until jq -e -c "select($filter)" "$file" 2>/dev/null | grep -q .; do
    (($(de_now_ms) < deadline)) || return 1
    /bin/sleep 0.02
  done
}

# de_sample <pid> <warmup s> <seconds>: prints "<mean %cpu> <mean rss KB>" from ps once a second.
de_sample() {
  local pid=$1 warm=$2 n=$3 i cpu rss sum_cpu=0 sum_rss=0
  /bin/sleep "$warm" # clock-wait: the perf budget is defined over a warm process (docs/PLAN.md "Speed")
  for ((i = 0; i < n; i++)); do
    read -r cpu rss < <(ps -o %cpu= -o rss= -p "$pid") || de_die "process $pid exited during sampling"
    sum_cpu=$(awk -v a="$sum_cpu" -v b="$cpu" 'BEGIN { print a + b }'); sum_rss=$((sum_rss + rss))
    /bin/sleep 1 # clock-wait: one ps sample per second is the measurement
  done
  awk -v c="$sum_cpu" -v r="$sum_rss" -v n="$n" 'BEGIN { printf "%.2f %d\n", c / n, r / n }'
}
