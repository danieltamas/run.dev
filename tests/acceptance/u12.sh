#!/usr/bin/env bash
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$ACCEPTANCE_REPO/tests/acceptance/support.sh"

# Acceptance: 2 builds from the same commit produce byte-identical ad hoc zips.
test_same_commit_builds_produce_byte_identical_ad_hoc_zips() {
  safe_contract
  need_file "$ACCEPTANCE_REPO/scripts/bundle.sh"
  assert python3 "$ACCEPTANCE_REPO/tests/acceptance/packaging.py" reproducible
}

# Acceptance: An update from the previous build swaps the app and the daemon, and a client sees the new version.
test_update_swaps_app_and_daemon_and_client_sees_new_version() {
  safe_contract
  need_file "$ACCEPTANCE_REPO/scripts/bundle.sh"
  assert python3 "$ACCEPTANCE_REPO/tests/acceptance/packaging.py" update
}

# Acceptance: A client with an older protocol major version shows "Update Run.dev" and sends no action.
test_older_protocol_client_shows_update_and_sends_no_action() {
  safe_contract
  start_peer
  local binary rc
  binary=$(binary_path rundev) || fail "rundev not built"
  acc_run "$binary" status --json > "$TEST_TMP/cli.out" 2> "$TEST_TMP/cli.err"; rc=$?
  [[ $rc == 3 ]] || fail "version mismatch exit was $rc, expected 3"
  assert grep -Fx 'Update Run.dev' "$TEST_TMP/cli.err"
  assert python3 "$support" wait-file "$TEST_TMP/peer.json"
  assert python3 "$support" peer-result "$TEST_TMP/peer.json"
  wait "$PEER_PID" || fail "protocol peer failed"
}

# Acceptance: The local registry edit passes `scripts/validate.py`.
test_local_registry_edit_passes_validator() {
  need_checkout REGISTRY_DIR
  need_file "$REGISTRY_DIR/scripts/validate.py"
  # The existing registry can validate with no Run.dev edit. Require the planned
  # Run.dev entry as a positive control before accepting the validator's exit code.
  assert python3 "$ACCEPTANCE_REPO/tests/acceptance/artifacts.py" registry "$REGISTRY_DIR"
  (cd "$REGISTRY_DIR" && acc_run python3 scripts/validate.py) || fail "local registry validation failed"
}

run_tests
