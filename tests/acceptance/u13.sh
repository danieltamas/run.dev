#!/usr/bin/env bash
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$ACCEPTANCE_REPO/tests/acceptance/support.sh"

# Acceptance: Every image in README and on the homepage is a render of a built feature.
test_every_readme_and_homepage_image_is_a_built_feature_render() {
  safe_contract
  local app
  app=$(binary_path RunDev) || fail "RunDev not built"
  assert acc_run "$app" --render-screenshots "$TEST_TMP/renders" --all-looks
  need_file "$TEST_TMP/renders/manifest.json"
  need_file "$ACCEPTANCE_REPO/docs/media/tui/manifest.json"
  assert python3 "$ACCEPTANCE_REPO/tests/acceptance/artifacts.py" images \
    "$ACCEPTANCE_REPO" "$TEST_TMP/renders/manifest.json" "$ACCEPTANCE_REPO/docs/media/tui/manifest.json"
}

# Acceptance: The 5 parity docs list the same commands and the same version.
test_parity_docs_list_same_commands_and_version() {
  safe_contract
  local binary
  binary=$(binary_path rundev) || fail "rundev not built"
  assert acc_run "$binary" --help > "$TEST_TMP/help.txt"
  assert acc_run "$binary" --version > "$TEST_TMP/version.txt"
  assert python3 "$support" doc-parity "$ACCEPTANCE_REPO" "$TEST_TMP/help.txt" "$TEST_TMP/version.txt"
}

# Acceptance: `impeccable detect` reports no new finding on `index.html`.
test_impeccable_detect_reports_no_new_homepage_finding() {
  local detector rc
  detector=$(command -v impeccable || true)
  if [[ -z $detector ]]; then
    detector=$(python3 "$support" detector "$REAL_HOME") || fail "impeccable not built"
  fi
  safe_contract
  (cd "$ACCEPTANCE_REPO" && acc_run "$detector" detect --json index.html) > "$TEST_TMP/impeccable.json"; rc=$?
  [[ $rc == 0 || $rc == 2 ]] || fail "impeccable detect failed: $rc"
  assert python3 "$support" findings "$TEST_TMP/impeccable.json" \
    "$ACCEPTANCE_REPO/tests/acceptance/fixtures/impeccable-baseline.json"
}

run_tests
