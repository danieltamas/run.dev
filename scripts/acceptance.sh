#!/usr/bin/env bash
# The plan's completion gate (docs/PLAN.md "Measured by"). Runs each step in order and stops at the
# first failure. Exit 0 only when every step passed.
set -uo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$repo"

version=$(awk -F'"' '/^version *=/ { print $2; exit }' Cargo.toml)
[[ -n $version ]] || { echo "acceptance: no version in Cargo.toml" >&2; exit 2; }

steps=(
  "scripts/gate.sh all"
  "scripts/e2e.sh all"
  "scripts/perf.sh all"
  "scripts/check.sh all"
  "release $version --check"
)
for step in "${steps[@]}"; do
  echo "acceptance: $step"
  # shellcheck disable=SC2086  # each step is a fixed command line
  $step || { rc=$?; echo "acceptance: FAILED at '$step' (exit $rc)" >&2; exit 1; }
done
echo "acceptance: ok"
