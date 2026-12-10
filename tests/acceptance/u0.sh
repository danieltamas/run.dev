#!/usr/bin/env bash
# U0 acceptance (docs/PLAN.md "U0. Feasibility checks, protocol, acceptance tests, scripts").
source "$(dirname "$0")/lib.sh"
repo=$ACCEPTANCE_REPO

# docs/feasibility.md records the 3 checks with the command, the output and the result.
test_feasibility_records_three_checks() {
  local doc=$repo/docs/feasibility.md n section
  need_file "$doc"
  for n in 1 2 3; do
    section=$(awk -v n="$n" '$0 ~ "^## " n "\\." { on = 1; print; next } /^## / { on = 0 } on' "$doc")
    [[ -n $section ]] || fail "feasibility.md has no section $n"
    grep -qE '^## [0-9]\. .*: (PASS|FAIL|deferred)' <<< "$section" || fail "section $n states no result"
    grep -q '`' <<< "$section" || fail "section $n names no command"
    (($(wc -l <<< "$section") >= 4)) || fail "section $n records no output"
  done
}

# scripts/gate.sh uN fails for every unit before implementation (red, not 0 tests).
# A unit marked done in the Progress table is green by then and is skipped.
test_unit_gates_red_before_implementation() {
  local u status rc checked=0
  for u in 1 2 5 3 4 6 7 8 9 10 11 12 13; do
    status=$(awk -F'|' -v u="U$u" '$2 ~ "^ *" u " *$" { print $6 }' "$repo/docs/PLAN.md")
    [[ -n $status ]] || fail "U$u is not in the Progress table"
    [[ $status =~ ^\ *done ]] && continue
    "$repo/scripts/gate.sh" "u$u" >"$TEST_TMP/gate-u$u.log" 2>&1; rc=$?
    ((rc == 1)) || { tail -20 "$TEST_TMP/gate-u$u.log" >&2; fail "gate u$u exited $rc, expected 1 (red)"; }
    checked=$((checked + 1))
  done
  echo "  $checked unit gates red"
}

# A changed acceptance test file makes scripts/check.sh fail until its hash is updated with a reason.
test_changed_acceptance_test_fails_check_until_rehashed() {
  local root=$TEST_TMP/tree target sum path
  mkdir -p "$root/docs"
  cp "$repo/docs/acceptance-hashes.txt" "$root/docs/"
  while IFS= read -r path; do
    mkdir -p "$(dirname "$root/$path")"
    cp "$repo/$path" "$root/$path"
  done < <(awk '!/^#/ && NF { print $2 }' "$root/docs/acceptance-hashes.txt")
  "$repo/scripts/check.sh" hashes --root "$root" >/dev/null 2>&1 || fail "check.sh hashes fails on the committed tree"
  # A file whose content no other entry shares: editing a symlinked file changes every entry that links to it.
  target=$(awk '!/^#/ && NF { n++; sum[n] = $1; path[n] = $2; seen[$1]++ }
    END { for (i = 1; i <= n; i++) if (seen[sum[i]] == 1) { print path[i]; exit } }' "$root/docs/acceptance-hashes.txt")
  [[ -n $target ]] || fail "acceptance-hashes.txt lists no file"
  echo "// tampered" >> "$root/$target"
  refute "$repo/scripts/check.sh" hashes --root "$root"
  sum=$(shasum -a 256 "$root/$target" | awk '{ print $1 }')
  awk -v t="$target" -v s="$sum" '$2 == t { print s "  " t; next } { print }' "$root/docs/acceptance-hashes.txt" > "$TEST_TMP/h"
  cp "$TEST_TMP/h" "$root/docs/acceptance-hashes.txt"
  refute "$repo/scripts/check.sh" hashes --root "$root"
  awk -v t="$target" -v s="$sum" '$2 == t { print s "  " t "  test: tamper check"; next } { print }' "$TEST_TMP/h" \
    > "$root/docs/acceptance-hashes.txt"
  assert "$repo/scripts/check.sh" hashes --root "$root"
}

run_tests
