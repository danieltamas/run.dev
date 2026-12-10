#!/usr/bin/env bash
# Shell acceptance harness. A unit script defines functions named test_*, sources this file, and
# calls run_tests last. run_tests runs each test in its own subshell and temp dir and prints
# "acceptance: <passed> passed, <failed> failed", the line scripts/gate.sh counts.
set -uo pipefail

ACCEPTANCE_REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
export ACCEPTANCE_REPO
# Each test runs with HOME in its temp dir; the toolchains keep their real homes.
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
export REAL_HOME=${REAL_HOME:-$HOME}

# Inside a test: stop the test with a message. The subshell exit marks it failed.
fail() { echo "  FAIL: $*" >&2; exit 1; }

# Inside a test: fail unless the command exits 0.
assert() { "$@" || fail "expected success: $*"; }

# Inside a test: fail unless the command exits non-zero.
refute() { if "$@"; then fail "expected failure: $*"; fi; }

# Inside a test: fail when a file the test needs does not exist.
need_file() { [[ -e $1 ]] || fail "${2:-$1} not built or missing: $1"; }

run_tests() {
  local name passed=0 failed=0 tmp
  for name in $(declare -F | awk '{ print $3 }' | grep '^test_' | sort); do
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/acc.XXXXXX")
    mkdir -p "$tmp/home" "$tmp/rundev"
    if (cd "$tmp" && export TEST_TMP=$tmp HOME=$tmp/home RUNDEV_HOME=$tmp/rundev && "$name"); then
      echo "ok   $name"; passed=$((passed + 1))
    else
      echo "FAIL $name"; failed=$((failed + 1))
    fi
    rm -rf "$tmp"
  done
  echo "acceptance: $passed passed, $failed failed"
  ((failed == 0 && passed > 0))
}
