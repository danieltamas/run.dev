#!/usr/bin/env bash
# Speed budgets (docs/PLAN.md "Quality criteria > Speed"). Each CPU figure: 30 s warm-up, then
# `ps -o %cpu=` once a second for 60 s, mean against the budget. Fails on any budget miss.
#   scripts/perf.sh [all|daemon|tui|app|proxy|events]
# Budgets change only with the owner (docs/PLAN.md). PERF_WARMUP and PERF_SAMPLES shorten a local
# trial run; a run with other values never counts as a pass.
set -uo pipefail
DE_NAME=perf
# shellcheck source=lib/daemon-env.sh
source "$(dirname "$0")/lib/daemon-env.sh"
mode=${1:-all}
[[ $mode =~ ^(all|daemon|tui|app|proxy|events)$ ]] || { echo "usage: perf.sh [all|daemon|tui|app|proxy|events]" >&2; exit 2; }
warm=${PERF_WARMUP:-30}
samples=${PERF_SAMPLES:-60}
failures=0

# budget <label> <value> <op> <limit> <unit>
budget() {
  if awk -v v="$2" -v l="$4" -v op="$3" 'BEGIN { exit !((op == "<" && v < l) || (op == "<=" && v <= l)) }'; then
    printf 'perf: ok   %-48s %s %s (budget %s %s)\n' "$1" "$2" "$5" "$3" "$4"
  else
    printf 'perf: FAIL %-48s %s %s (budget %s %s)\n' "$1" "$2" "$5" "$3" "$4" >&2; failures=$((failures + 1))
  fi
}

de_setup
de_project harbor 3
de_project lumen 3
de_start_daemon
start_all() {
  local p
  for p in harbor lumen; do
    de_request probe "{\"type\":\"action\",\"id\":\"start_project:$p\",\"action\":\"start_project\",\"target\":{\"project\":\"$p\"}}" >/dev/null \
      || de_die "could not start project $p"
  done
}
start_all

perf_daemon() {
  local cpu rss
  read -r cpu rss < <(de_sample "$DE_DAEMON_PID" "$warm" "$samples")
  budget "daemon idle, 6 services, no subscriber: CPU" "$cpu" "<" 0.5 "%"
  budget "daemon idle, 6 services, no subscriber: RSS" "$((rss / 1024))" "<=" 20 "MB"
  echo "perf: note daemon RSS target is about 15 MB; measured $((rss / 1024)) MB"
  de_spawn "$RUNDEV_PROBE_BIN" --client app watch --subscribe resources --timeout-ms $(((warm + samples + 30) * 1000))
  local sub=$DE_LAST_PID
  read -r cpu rss < <(de_sample "$DE_DAEMON_PID" "$warm" "$samples")
  budget "daemon with 1 resources subscriber: CPU" "$cpu" "<" 1.5 "%"
  kill "$sub" 2>/dev/null
}

perf_tui() {
  local cpu rss tui
  de_spawn script -q /dev/null "$RUNDEV_BIN"
  /bin/sleep 1 # clock-wait: script(1) forks the TUI; give it a moment before reading its pid
  tui=$(pgrep -P "$DE_LAST_PID" | head -1)
  [[ -n $tui ]] || de_die "the TUI did not start"
  read -r cpu rss < <(de_sample "$tui" "$warm" "$samples")
  budget "TUI open: CPU" "$cpu" "<" 3 "%"
  kill "$tui" 2>/dev/null
}

perf_app() {
  local cpu rss
  [[ -x $RUNDEV_APP_BIN ]] || de_die "RunDev not built: $RUNDEV_APP_BIN"
  de_spawn "$RUNDEV_APP_BIN"
  local app=$DE_LAST_PID
  read -r cpu rss < <(de_sample "$app" "$warm" "$samples")
  budget "app, panel closed: CPU" "$cpu" "<" 0.3 "%"
  budget "app, panel closed: RSS" "$((rss / 1024))" "<" 60 "MB"
  kill "$app" 2>/dev/null; wait "$app" 2>/dev/null
  de_spawn "$RUNDEV_APP_BIN" --panel-open
  app=$DE_LAST_PID
  read -r cpu rss < <(de_sample "$app" "$warm" "$samples")
  budget "app, panel open: CPU" "$cpu" "<" 1 "%"
  kill "$app" 2>/dev/null
}

# Added latency of the proxy: p50 through the proxy minus p50 direct, 200 requests each.
perf_proxy() {
  local snap http port domain direct via
  snap=$(de_snapshot) || de_die "no snapshot"
  http=$(jq -r '.proxy.http_port' <<< "$snap")
  port=$(jq -r '.projects[] | select(.name == "harbor") | .services[] | select(.name == "s1") | .port' <<< "$snap")
  domain=$(jq -r '.projects[] | select(.name == "harbor") | .services[] | select(.name == "s1") | .domain' <<< "$snap")
  [[ $http =~ ^[0-9]+$ && $port =~ ^[0-9]+$ && -n $domain ]] || de_die "snapshot lacks proxy port or harbor/s1"
  p50() { for _ in $(seq 200); do curl -s -o /dev/null -w '%{time_total}\n' "$@"; done | sort -n | awk '{ a[NR] = $1 } END { print a[int(NR / 2)] * 1000 }'; }
  direct=$(p50 "http://127.0.0.1:$port/")
  via=$(p50 --resolve "$domain:$http:127.0.0.1" "http://$domain:$http/")
  budget "proxy added latency, p50" "$(awk -v a="$via" -v b="$direct" 'BEGIN { printf "%.3f", a - b }')" "<" 1 "ms"
}

# Event from daemon to a client: 20 restarts, the slowest action event against the send time.
perf_events() {
  local log=$DE_TMP/perf-events.ndjson worst=0 i sent recv id
  de_spawn sh -c "exec \"\$0\" --client app watch --timeout-ms 60000 > \"\$1\"" "$RUNDEV_PROBE_BIN" "$log"
  de_wait_for "$log" '.msg.type == "snapshot"' || de_die "the watcher got no snapshot"
  for i in $(seq 20); do
    id="restart:harbor/s2:$i"
    sent=$(de_now_ms)
    de_request tui "{\"type\":\"action\",\"id\":\"$id\",\"action\":\"restart\",\"target\":{\"project\":\"harbor\",\"service\":\"s2\"}}" >/dev/null
    de_wait_for "$log" ".msg.kind == \"action\" and .msg.action.id == \"$id\"" || { worst=999999; break; }
    recv=$(jq -s -r --arg id "$id" 'map(select(.msg.kind == "action" and .msg.action.id == $id)) | first | .recv_ms' "$log")
    ((recv - sent > worst)) && worst=$((recv - sent))
  done
  budget "event from daemon to a client, worst of 20" "$worst" "<" 100 "ms"
}

case $mode in
  all) perf_daemon; perf_tui; perf_app; perf_proxy; perf_events ;;
  *) "perf_$mode" ;;
esac

if [[ $warm != 30 || $samples != 60 ]]; then
  echo "perf: trial run (warm-up $warm s, $samples samples); not a pass" >&2; exit 1
fi
((failures)) && { echo "perf: $failures budgets missed" >&2; exit 1; }
echo "perf: ok ($mode)"
