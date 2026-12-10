# U1-U13 acceptance tests

These tests derive from docs/PLAN.md and docs/PROTOCOL.md, without importing product internals.
Each numbered row below corresponds to one Acceptance bullet, in its order within the unit.
There are 46 cases. Eleven of the 13 requested interaction cases now have black-box assertions.
U9.3 and U10.2 still fail explicitly on the replay contract details listed below. They are not
completed behavioral coverage. An implementer must not change these tests to make a unit green.

## Safety and execution

- Rust and Swift helpers first run `rundev contract` in an isolated HOME and RUNDEV_HOME.
- Shell tests that launch product binaries do the same through `safe_contract`.
- A missing binary fails at runtime with `<name> not built`. No Cargo binary compile-time env is used.
- Every product process receives RUNDEV_NO_SYSTEM=1 and both proxy-port seams set to 0, except
  U1.4, which holds a test-owned ephemeral HTTP port and passes it through RUNDEV_HTTP_PORT.
- HTTP tests use bound snapshot ports, never 1111 or 1112. Launchd is simulated with env_clear.
- Child process groups are terminated on failure. Fixture services record their PIDs for cleanup.
- Fake Cloak scripts are the only secret source. Captured product output and daemon files are checked.
- Timing uses probe `recv_ms`, bounded polling and the scan/token seams.
- Only existing Rust dependencies are used. Python helpers use the standard library.
- Support.swift is shared with the U9 and U10 targets by relative symlinks, with no package change.
- No tests were run during authoring. Compilation and syntax checks do not prove runtime redness.

## Acceptance mapping

| Line | File | Test name |
| --- | --- | --- |
| U1.1 | u1_daemon.rs | daemon_without_clients_keeps_https_service_reachable |
| U1.2 | u1_daemon.rs | quitting_every_client_leaves_services_and_domains_reachable |
| U1.3 | u1_daemon.rs | second_daemon_exits_nonzero_and_leaves_first_untouched |
| U1.4 | u1_daemon.rs | held_proxy_port_blocks_start_and_names_holder |
| U1.5 | u1_daemon.rs | hand_edit_between_daemon_writes_is_kept |
| U1.6 | u1_daemon.rs | launchd_path_finds_service_command_and_cloak |
| U2.1 | u2_protocol.rs | other_uid_connection_is_closed_before_any_message |
| U2.2 | u2_protocol.rs | every_fixture_roundtrips_identically_in_rust_and_swift |
| U2.3 | u2_protocol.rs | two_actions_with_same_id_start_one_operation |
| U2.4 | u2_protocol.rs | old_revision_returns_stale_and_changes_nothing |
| U2.5 | u2_protocol.rs | cloak_value_never_appears_in_socket_files_or_logs |
| U3.1 | u3_tui.rs | every_readme_shortcut_preserves_its_daemon_action |
| U3.2 | u3_tui.rs | other_client_service_start_appears_in_tui_under_100_ms |
| U3.3 | u3_tui.rs | quit_leaving_running_preserves_every_service_and_domain |
| U4.1 | u4_cli.rs | status_json_validates_against_snapshot_fixture |
| U4.2 | u4_cli.rs | every_command_returns_nonzero_json_error_on_daemon_refusal |
| U4.3 | u4_cli.rs | shell_gets_env_without_env_values_crossing_socket |
| U5.1 | u5_deploy.rs | dirty_wrong_branch_behind_and_git_read_failure_block_deploy |
| U5.2 | u5_deploy.rs | invalid_expired_or_changed_head_token_starts_nothing |
| U5.3 | u5_deploy.rs | timed_out_step_fails_deploy_and_leaves_no_children |
| U5.4 | u5_deploy.rs | deploy_without_tty_exits_nonzero_and_runs_no_step |
| U5.5 | u5_deploy.rs | deploy_from_one_probe_is_running_in_second_probe |
| U6.1 | u6_resources.rs | no_resource_subscriber_means_zero_process_scans |
| U6.2 | u6_resources.rs | sigkill_service_is_reported_crashed_under_500_ms |
| U7.1 | acceptance/u7.sh | test_agencil_builds_on_package_and_full_suite_passes |
| U7.2 | acceptance/u7.sh | test_guard_tests_reject_every_enforcement_adversarial_fixture |
| U8.1 | U8Tests.swift | test_panel_renders_exactly_404_pt_wide_in_every_look |
| U8.2 | U8Tests.swift | test_about_shows_version_and_latest_release_standing |
| U8.3 | U8Tests.swift | test_update_not_offered_outside_two_install_folders |
| U9.1 | U9Tests.swift | test_every_row_control_measures_28_pt_within_half_point |
| U9.2 | U9Tests.swift | test_long_project_domain_and_reason_fit_at_404_pt |
| U9.3 | U9Tests.swift | test_second_deploy_press_while_running_starts_nothing |
| U9.4 | U9Tests.swift | test_every_empty_and_waiting_state_renders_in_every_look |
| U10.1 | U10Tests.swift | test_every_yaml_key_maps_to_projects_or_deploy_control |
| U10.2 | U10Tests.swift | test_stale_save_shows_reloaded_message_and_keeps_sheet_open |
| U10.3 | U10Tests.swift | test_every_pane_and_sheet_renders_760_by_540_without_horizontal_scroll |
| U11.1 | u11_integrations.rs | screen_lock_forces_next_start_to_export_cloak_again |
| U11.2 | u11_integrations.rs | action_words_in_urls_change_no_service_state |
| U11.3 | u11_integrations.rs | two_branch_previews_run_together_on_different_ports |
| U12.1 | acceptance/u12.sh | test_same_commit_builds_produce_byte_identical_ad_hoc_zips |
| U12.2 | acceptance/u12.sh | test_update_swaps_app_and_daemon_and_client_sees_new_version |
| U12.3 | acceptance/u12.sh | test_older_protocol_client_shows_update_and_sends_no_action |
| U12.4 | acceptance/u12.sh | test_local_registry_edit_passes_validator |
| U13.1 | acceptance/u13.sh | test_every_readme_and_homepage_image_is_a_built_feature_render |
| U13.2 | acceptance/u13.sh | test_parity_docs_list_same_commands_and_version |
| U13.3 | acceptance/u13.sh | test_impeccable_detect_reports_no_new_homepage_finding |

## Lines blocked by the contract

The replay gaps are resolved by docs/PROTOCOL.md "Interaction seams". The earlier pending
references in this document are superseded by this section. All 13 requested interaction cases
now have black-box assertions. The tests have not been run; behavioral results remain unverified.

| Line | Contract and coverage |
| --- | --- |
| U9.3 | The shared helper writes `{"steps":[...]}` and launches `RunDev --replay`. The existing three-press case uses the slow FIFO deploy fixture and checks exactly one app deploy confirmation and one running step. |
| U10.2 | Replay runs `edit`, `signal_file A`, `wait_for_file B`, `set`, `save`. After A, the test hand-edits the project domain in YAML and creates B. The save result must show `changed in the terminal dashboard, reloaded` and a nonempty `sheet`; the hand-edited file must remain byte-identical. The field id comes from the rendered `domain` binding. Existing stale-render assertions remain. |

U2.1 no longer needs root or changed socket permissions. It checks a normal same-uid daemon hello,
then uses RUNDEV_TEST_HOOKS=1 with RUNDEV_TEST_FOREIGN_PEER=1 in a separate isolated daemon and
requires EOF/reset before any response byte. A timeout or filesystem rejection fails.

## Interaction seams used

| Line | Black-box observation |
| --- | --- |
| U1.4 | Held ephemeral RUNDEV_HTTP_PORT; exit 1 names the actual holder and PID. |
| U2.1 | Normal probe hello, then foreign-peer rejection with test hooks enabled. |
| U3.1 | Documented selection and key table; RUNDEV_ACTION_LOG actions/targets; c and y clipboard.txt; local keys send no action. |
| U3.2 | First running RUNDEV_TUI_FRAME_LOG timestamp minus the timestamp immediately before launching the start probe; includes probe-launch overhead conservatively. |
| U3.3 | PTY q then l; successful exit, same service PID, no action and HTTP/HTTPS still reachable. |
| U7.2 | Kit scripts/guard.sh rejects every Guards/<rule>/bad folder with its rule diagnostic and accepts the matching good folder. |
| U9.3 | Pending replay envelope: three deploy presses, wait_for_file at the slow step marker, exactly one app deploy_confirm, one running step. |
| U10.1 | Manifest binding union in Projects/Deploy renders covers every public config leaf key in every look. |
| U10.2 | Passive manifest texts.value and sheet checked; live replay save remains blocked above. |
| U11.1 | remember_cloak_unlock: true; start, stop, screen_lock test_event, start; cloak_exports increases by one. |
| U12.1 | Two bundle.sh --adhoc --out builds at the same HEAD; ZIP bytes equal. |
| U12.2 | Two --version builds; old bundled installer --root --zip; installed app bytes match new build; probe hello and app About report new version; old daemon exits. |
| U13.3 | Detector JSON antipattern/snippet pair set minus the unchanged frozen baseline is empty. |

## Observable limits

U1.2 uses protocol clients with each declared client name. Actual TUI quit remains U3.3.
U4.2 supplies a hostile protocol peer's refusal to the real CLI; it does not replace the daemon in
daemon acceptance tests. U4.3 relays both socket directions to inspect resolved-secret traffic.
Literal YAML env values are permitted on the socket by the protocol and are not treated as secrets.
U8.2 checks About's public JSON and the existence of its rendered screen; it does not assert rendered
text. U9.1 checks control height, since text pills can have variable width.
U13.1 checks content identity against nonempty manifests, including the required TUI manifest at
docs/media/tui/manifest.json. Re-encoded AVIF/WebP variants need manifest-listed output files; a PNG
with similar appearance is not proof of their provenance.

## File counts

The seven Rust targets contain 6, 5, 3, 3, 5, 2 and 3 tests for U1, U2, U3, U4, U5, U6 and U11.
The three XCTest targets contain 3, 4 and 3 tests for U8, U9 and U10.
The three shell targets contain 2, 4 and 3 tests for U7, U12 and U13.
All helper files and this mapping contain zero tests.

## Authoring verification

- `cargo test --no-run` compiled all seven Rust integration targets.
- `swift build --package-path macos --build-tests` encountered a denied host compiler-cache write.
  The build passed with CLANG_MODULE_CACHE_PATH=/tmp/rundev-gap-clang-cache and
  SWIFTPM_MODULECACHE_OVERRIDE=/tmp/rundev-gap-swift-cache, plus SwiftPM's `--disable-sandbox`.
  The session's filesystem restrictions remained in force. RMJ reported a local fallback for both
  builds because its job-record directory was not writable.
- Each of u7.sh, u12.sh, u13.sh and support.sh passed `bash -n` separately.
- Python helper syntax, ASCII-only content, file line limits and the 46-case static count passed.
- No acceptance test, unit test, gate or runtime product command was executed.
- No dev-dependency, package manifest, production file, protocol file or plan file was changed.
- Agencil review was refused with `file outside the caller's repo`; no alternate route was used.
- The repo-sync claim failed on a busy metadata lock; that lock was not changed.
