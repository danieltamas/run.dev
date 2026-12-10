#!/usr/bin/env bash
# End to end (docs/PLAN.md "Measured by", step 2). Starts a daemon on a temp home, attaches 2 clients
# named tui and app, runs every action from each client, and checks that both clients see each
# action's event in under 100 ms and end with identical snapshots.
#   scripts/e2e.sh [all|tui|app]
#   all  2 rundev-probe clients named tui and app (the protocol path)
#   tui  as all, and the real TUI attached in a pseudo-terminal must show as client "tui"
#   app  as all, and the real RunDev app must show as client "app"
set -uo pipefail
DE_NAME=e2e
# shellcheck source=lib/daemon-env.sh
source "$(dirname "$0")/lib/daemon-env.sh"
mode=${1:-all}
[[ $mode =~ ^(all|tui|app)$ ]] || { echo "usage: e2e.sh [all|tui|app]" >&2; exit 2; }

budget_ms=100
failures=0
bad() { echo "e2e: FAIL $*" >&2; failures=$((failures + 1)); }

de_setup
de_project harbor 2
de_deploy_project lumen
de_start_daemon

for c in tui app; do
  log=$DE_TMP/watch-$c.ndjson
  de_spawn sh -c "exec \"\$0\" --client $c watch --timeout-ms 120000 > \"\$1\"" "$RUNDEV_PROBE_BIN" "$log"
done
de_wait_for "$DE_TMP/watch-tui.ndjson" '.msg.type == "snapshot"' || bad "client tui got no snapshot"
de_wait_for "$DE_TMP/watch-app.ndjson" '.msg.type == "snapshot"' || bad "client app got no snapshot"

# run_action <actor> <id> <action> <target json> [args json]
run_action() {
  local actor=$1 id=$2 action=$3 target=$4 args=${5:-'{}'} sent reply c recv
  sent=$(de_now_ms)
  reply=$(de_request "$actor" "$(jq -nc --arg id "$id" --arg a "$action" --argjson t "$target" --argjson g "$args" \
    '{type: "action", id: $id, action: $a, target: $t, args: $g}')") || { bad "$actor $action refused: $reply"; return; }
  for c in tui app; do
    if ! de_wait_for "$DE_TMP/watch-$c.ndjson" ".msg.kind == \"action\" and .msg.action.id == \"$id\"" 10000; then
      bad "client $c saw no event for $id"; continue
    fi
    recv=$(jq -s -r --arg id "$id" 'map(select(.msg.kind == "action" and .msg.action.id == $id)) | first | .recv_ms' \
      "$DE_TMP/watch-$c.ndjson")
    ((recv - sent < budget_ms)) || bad "client $c saw $id after $((recv - sent)) ms (budget $budget_ms ms)"
  done
}

for actor in tui app; do
  run_action "$actor" "start:harbor/s1:$actor" start '{"project":"harbor","service":"s1"}'
  run_action "$actor" "restart:harbor/s1:$actor" restart '{"project":"harbor","service":"s1"}'
  run_action "$actor" "stop:harbor/s1:$actor" stop '{"project":"harbor","service":"s1"}'
  run_action "$actor" "start_project:harbor:$actor" start_project '{"project":"harbor"}'
  run_action "$actor" "stop_project:harbor:$actor" stop_project '{"project":"harbor"}'
  prepared=$(de_request "$actor" '{"type":"action","id":"deploy_prepare:lumen","action":"deploy_prepare","target":{"project":"lumen"}}') \
    || bad "$actor deploy_prepare refused: $prepared"
  token=$(jq -r '.token // empty' <<< "$prepared")
  if [[ -n $token ]]; then
    run_action "$actor" "deploy:lumen:$actor" deploy_confirm '{"project":"lumen"}' "$(jq -nc --arg t "$token" '{token: $t}')"
    for c in tui app; do
      de_wait_for "$DE_TMP/watch-$c.ndjson" '.msg.kind == "deploy" and .msg.project == "lumen" and .msg.deploy.state != "running"' 30000 \
        || bad "client $c saw no finished deploy of lumen"
    done
  else
    bad "$actor deploy_prepare returned no token"
  fi
  run_action "$actor" "stop_all:$actor" stop_all '{}'
done

# wait_client <name>: the real surface shows up in the daemon's client list. The watchers above
# claim the same names, so count: the real one makes it 2.
wait_client() {
  local deadline=$(($(de_now_ms) + 10000))
  until de_snapshot | jq -e --arg n "$1" '[.clients[] | select(.name == $n)] | length >= 2' >/dev/null 2>&1; do
    (($(de_now_ms) < deadline)) || { bad "the real $1 did not connect as client $1"; return; }
    /bin/sleep 0.05
  done
}
case $mode in
  tui) de_spawn script -q /dev/null "$RUNDEV_BIN"; wait_client tui ;;
  app)
    [[ -x $RUNDEV_APP_BIN ]] || de_die "RunDev not built: $RUNDEV_APP_BIN"
    de_spawn "$RUNDEV_APP_BIN"; wait_client app ;;
esac
# Both clients end with the same state. Volatile fields: req, seq (each probe connection is a
# `clients` event, so two snapshots taken one after the other never share a seq), and clients.
a=$(de_snapshot tui | jq -S 'del(.req, .seq, .clients)') || bad "no snapshot for tui"
b=$(de_snapshot app | jq -S 'del(.req, .seq, .clients)') || bad "no snapshot for app"
[[ $a == "$b" ]] || { bad "clients tui and app see different snapshots"; diff <(echo "$a") <(echo "$b") | head -20 >&2; }

if ((failures)); then echo "e2e: $failures failures ($mode)" >&2; exit 1; fi
echo "e2e: ok ($mode)"
