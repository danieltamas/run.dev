#!/usr/bin/env bash
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$ACCEPTANCE_REPO/tests/acceptance/support.sh"
export RUNDEV_KIT_DIR=${RUNDEV_KIT_DIR:-$REAL_HOME/Sites/mac-kit}

# Acceptance: RunDev builds with MacKit from Vendor/mac-kit, matching the kit checkout.
test_rundev_builds_with_mackit_target() {
  need_checkout RUNDEV_KIT_DIR
  need_file "$ACCEPTANCE_REPO/macos/Package.swift"
  export CLANG_MODULE_CACHE_PATH="$TEST_TMP/clang-cache"
  export SWIFTPM_MODULECACHE_OVERRIDE="$TEST_TMP/swift-cache"
  # clock-wait: this acceptance line requires a full macos package build.
  assert python3 "$support" run-build rmj run --to local -- swift build \
    --package-path "$ACCEPTANCE_REPO/macos" --scratch-path "$TEST_TMP/macos-build"
  assert acc_run swift package --package-path "$ACCEPTANCE_REPO/macos" describe --type json \
    > "$TEST_TMP/package.json"
  assert python3 "$support" target-dependency "$TEST_TMP/package.json" "$ACCEPTANCE_REPO/macos"
  local part vendor="$ACCEPTANCE_REPO/macos/Vendor/mac-kit"
  for part in Package.swift LICENSE Sources/ scripts/guard.sh scripts/guard/; do
    need_file "$RUNDEV_KIT_DIR/$part"
    need_file "$vendor/$part"
    assert diff -r "$RUNDEV_KIT_DIR/$part" "$vendor/$part"
  done
}

# Acceptance: The guard tests fail on the adversarial fixtures.
test_guard_tests_reject_every_enforcement_adversarial_fixture() {
  need_checkout RUNDEV_KIT_DIR
  safe_contract
  need_file "$RUNDEV_KIT_DIR/scripts/guard.sh"
  assert python3 "$support" guards "$RUNDEV_KIT_DIR"
}

run_tests
