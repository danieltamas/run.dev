#!/usr/bin/env bash
# Run one unit's acceptance test target (docs/PLAN.md "Measured by").
#   scripts/gate.sh <u0..u13|all>
# Exit 0: the target ran at least 1 test and every test passed.
# Exit 1: the target ran and at least 1 test failed (red).
# Exit 2: the target did not build, ran 0 tests, or does not exist. Never read as a pass.
#
# Harness per unit (docs/PROTOCOL.md "Test contract"):
#   Rust  tests/uN_*.rs                  U1 U2 U3 U4 U5 U6 U11
#   Swift macos/Tests/UNTests (XCTest)   U8 U9 U10
#   Shell tests/acceptance/uN.sh         U0 U7 U12 U13
set -uo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$repo"

rust_units=" u1 u2 u3 u4 u5 u6 u11 "
swift_units=" u8 u9 u10 "
shell_units=" u0 u7 u12 u13 "
all_units="u0 u1 u2 u5 u3 u4 u6 u7 u8 u9 u10 u11 u12 u13"

usage() { echo "usage: gate.sh <u0..u13|all>" >&2; exit 2; }
(($# == 1)) || usage
unit=$1

if [[ $unit == all ]]; then
  worst=0
  for u in $all_units; do
    "$0" "$u"; rc=$?
    echo "gate: $u exit $rc"
    ((rc > worst)) && worst=$rc
  done
  exit $worst
fi

# Tests never see the owner's config dir or ports; each test also makes its own temp home.
export RUNDEV_NO_SYSTEM=1 RUNDEV_HTTP_PORT=0 RUNDEV_HTTPS_PORT=0 RUNDEV_AUTOSTART=0
export RUNDEV_BIN=${RUNDEV_BIN:-$repo/target/debug/rundev}
export RUNDEV_PROBE_BIN=${RUNDEV_PROBE_BIN:-$repo/target/debug/rundev-probe}
export RUNDEV_APP_BIN=${RUNDEV_APP_BIN:-$repo/macos/.build/debug/RunDev}

log=$(mktemp "${TMPDIR:-/tmp}/gate-$unit.XXXXXX")
trap 'rm -f "$log"' EXIT

# Build every binary the tests may drive. A failed build stops the gate with exit 2: tests must never run
# against a binary left from an earlier build (review C31).
build_bins() {
  cargo build --bins >/dev/null 2>&1 || { echo "gate: cargo build --bins failed" >&2; exit 2; }
  if [[ -f macos/Package.swift ]] && grep -q 'executableTarget(name: "RunDev"' macos/Package.swift; then
    swift build --package-path macos --product RunDev >/dev/null 2>&1 \
      || { echo "gate: the RunDev app did not build" >&2; exit 2; }
  fi
}

# Prints "<ran> <failed>" from a finished run log, or nothing when no summary line exists.
count_rust() {
  awk '/^test result:/ { for (i = 1; i <= NF; i++) { if ($(i+1) ~ /^passed/) p += $i; if ($(i+1) ~ /^failed/) f += $i }; seen = 1 }
       END { if (seen) print p + f, f }' "$log"
}
count_swift() {
  # XCTest: "Executed 7 tests, with 2 failures (0 unexpected) in ..."; the last line is the total.
  grep -E 'Executed [0-9]+ tests?, with [0-9]+ failures?' "$log" | tail -1 \
    | sed -E 's/.*Executed ([0-9]+) tests?, with ([0-9]+) failures?.*/\1 \2/'
}
count_shell() {
  grep -E '^acceptance: [0-9]+ passed, [0-9]+ failed' "$log" | tail -1 \
    | sed -E 's/^acceptance: ([0-9]+) passed, ([0-9]+) failed.*/\1 \2/' | awk '{ print $1 + $2, $2 }'
}

verdict() { # <exit of the runner> <"ran failed">
  local rc=$1 ran failed
  read -r ran failed <<< "${2:-}"
  if [[ -z ${ran:-} ]]; then
    echo "gate: $unit did not build or printed no test summary (exit $rc)" >&2; tail -30 "$log" >&2; exit 2
  fi
  if ((ran == 0)); then echo "gate: $unit ran 0 tests" >&2; exit 2; fi
  if ((failed > 0 || rc != 0)); then echo "gate: $unit red: $failed of $ran failed" >&2; exit 1; fi
  echo "gate: $unit green: $ran passed"; exit 0
}

if [[ $rust_units == *" $unit "* ]]; then
  n=${unit#u}
  files=(tests/u"${n}"_*.rs)
  [[ -f ${files[0]} ]] || { echo "gate: no tests/u${n}_*.rs" >&2; exit 2; }
  build_bins
  args=()
  for f in "${files[@]}"; do args+=(--test "$(basename "$f" .rs)"); done
  cargo test "${args[@]}" -- --test-threads=4 >"$log" 2>&1; rc=$?
  cat "$log"
  verdict $rc "$(count_rust)"
elif [[ $swift_units == *" $unit "* ]]; then
  target="U${unit#u}Tests"
  [[ -d macos/Tests/$target ]] || { echo "gate: no macos/Tests/$target" >&2; exit 2; }
  build_bins
  swift test --package-path macos --filter "$target" >"$log" 2>&1; rc=$?
  cat "$log"
  verdict $rc "$(count_swift)"
elif [[ $shell_units == *" $unit "* ]]; then
  script=tests/acceptance/$unit.sh
  [[ -f $script ]] || { echo "gate: no $script" >&2; exit 2; }
  [[ $unit == u0 ]] || build_bins
  if [[ $unit == u7 ]]; then
    # The kit's source of truth is the mac-kit checkout (D5); RunDev builds on its copy in macos/Vendor. The guard
    # command is built here, once, like every other binary a test drives (its tests allow 10 s a run).
    export RUNDEV_KIT_DIR=${RUNDEV_KIT_DIR:-$HOME/Sites/mac-kit}
    [[ -x $RUNDEV_KIT_DIR/scripts/guard.sh ]] && "$RUNDEV_KIT_DIR/scripts/guard.sh" "$RUNDEV_KIT_DIR/Sources/Kit" >/dev/null 2>&1
  fi
  # U12: the registry edit is prepared in a local clone of danieltamas/registry and never pushed from here.
  [[ $unit == u12 ]] && export REGISTRY_DIR=${REGISTRY_DIR:-$HOME/Sites/registry-rundev-app}
  bash "$script" >"$log" 2>&1; rc=$?
  cat "$log"
  verdict $rc "$(count_shell)"
else
  usage
fi
