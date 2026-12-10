#!/usr/bin/env bash
# Static checks for the daemon and app plan (docs/PLAN.md "Measured by", step 4).
#   scripts/check.sh [all|size|ascii|parity|names|hashes]... [--root <dir>] [--base <rev>]
# size    files added on this branch have at most 500 lines (.rs .swift .sh .md .py)
# ascii   files added on this branch have no typographic punctuation or invisible characters
# parity  the 5 parity docs carry the Cargo.toml version and name every CLI command
# names   fixtures, tests and demo data carry no name from scripts/forbidden-names.txt
# hashes  every acceptance test file matches docs/acceptance-hashes.txt, which gives a reason per line
# --root  the tree to check (default: this checkout); --base  the revision "added" is measured from
#         (default: the merge-base with main)
set -uo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd -P)
root=$repo
base=
checks=()
while (($#)); do
  case $1 in
    --root) root=$(cd "$2" && pwd -P) || exit 2; shift ;;
    --base) base=$2; shift ;;
    all|size|ascii|parity|names|hashes) checks+=("$1") ;;
    *) echo "usage: check.sh [all|size|ascii|parity|names|hashes]... [--root <dir>] [--base <rev>]" >&2; exit 2 ;;
  esac
  shift
done
((${#checks[@]})) || checks=(all)
[[ " ${checks[*]} " == *" all "* ]] && checks=(size ascii parity names hashes)

failed=0
fail() { echo "check: $*" >&2; failed=1; }

# Files added on this branch, committed or not. Existing files predate the rule and are not checked.
added_files() {
  local b=$base
  if [[ -z $b ]]; then
    b=$(git -C "$root" merge-base HEAD main 2>/dev/null) || { fail "no merge-base with main; pass --base"; return 1; }
  fi
  { git -C "$root" diff --name-only --diff-filter=A "$b" -- . && git -C "$root" ls-files --others --exclude-standard; } \
    | sort -u | while IFS= read -r f; do [[ -f $root/$f ]] && printf '%s\n' "$f"; done
}

check_size() {
  local f lines list
  list=$(added_files) || return
  while IFS= read -r f; do
    [[ -n $f && $f =~ \.(rs|swift|sh|md|py)$ ]] || continue
    lines=$(awk 'END { print NR }' "$root/$f")
    ((lines <= 500)) || fail "$f has $lines lines (limit 500)"
  done <<< "$list"
}

check_ascii() {
  local list hits
  list=$(added_files) || return
  list=$(grep -vE '\.(png|jpg|jpeg|avif|webp|icns|pdf|zip)$' <<< "$list" | grep -v '^$') || return 0
  hits=$(cd "$root" && tr '\n' '\0' <<< "$list" | xargs -0 perl -CSD -ne 'print "$ARGV:$.: non-ASCII punctuation\n" if /[\x{2010}-\x{2015}\x{2018}-\x{201F}\x{2026}\x{00A0}\x{00AD}\x{200B}-\x{200F}\x{202A}-\x{202E}\x{2060}\x{FEFF}]/; close ARGV if eof') \
    || { fail "the punctuation scan failed"; return; }
  [[ -z $hits ]] || { echo "$hits" >&2; fail "non-ASCII punctuation in added files"; }
}

check_parity() {
  local version cmds doc cmd docs=(README.md src/docs/ARCHITECTURE.md llms.txt SKILL.md rundev/SKILL.md)
  [[ -f $root/SPEC.md ]] && docs+=(SPEC.md)
  version=$(awk -F'"' '/^version *=/ { print $2; exit }' "$root/Cargo.toml")
  [[ -n $version ]] || { fail "no version in Cargo.toml"; return; }
  # Commands are the visible variants of `enum Commands` in src/main.rs, in clap's kebab case. A variant
  # under `#[command(hide = true)]` is test or install plumbing, not a user command, so docs need not name it.
  cmds=$(awk '/^enum Commands/ { on = 1; next } on && /^}/ { exit }
    on && /^    #\[command\(hide = true\)\]/ { hide = 1; next }
    on && /^    [A-Z][A-Za-z]*( \{|,|$)/ { sub(/^ +/, ""); sub(/[ ,{].*/, ""); if (!hide) print; hide = 0 }' "$root/src/main.rs" \
    | sed -E 's/([a-z])([A-Z])/\1-\2/g' | tr '[:upper:]' '[:lower:]')
  [[ -n $cmds ]] || { fail "no commands found in src/main.rs"; return; }
  for doc in "${docs[@]}"; do
    [[ -f $root/$doc ]] || { fail "parity doc $doc is missing"; continue; }
    grep -qF "$version" "$root/$doc" || fail "$doc does not name version $version"
    while IFS= read -r cmd; do
      grep -qE "(rundev|run\.dev) $cmd\b" "$root/$doc" || fail "$doc does not name the command \`rundev $cmd\`"
    done <<< "$cmds"
  done
}

check_names() {
  local names=$root/scripts/forbidden-names.txt hits targets=() t
  [[ -f $names ]] || { echo "check: names skipped, scripts/forbidden-names.txt is absent (git-ignored, owner's list)"; return; }
  for t in protocol/fixtures tests macos/Tests macos/Sources/RunDev/Demo; do
    [[ -e $root/$t ]] && targets+=("$root/$t")
  done
  ((${#targets[@]})) || return 0
  hits=$(grep -rniwFf <(grep -v '^#' "$names" | grep -v '^[[:space:]]*$') "${targets[@]}" 2>/dev/null || true)
  [[ -z $hits ]] || { echo "${hits//"$root"\//}" >&2; fail "a forbidden name appears in fixtures, tests or demo data"; }
}

# docs/acceptance-hashes.txt: "<sha256>  <path>  <reason>" per line, '#' starts a comment.
# Every file under tests/ and macos/Tests/ must be listed, unchanged, with a non-empty reason.
check_hashes() {
  local manifest=$root/docs/acceptance-hashes.txt sum path reason actual listed=" "
  [[ -f $manifest ]] || { fail "docs/acceptance-hashes.txt is missing"; return; }
  while IFS= read -r line; do
    [[ -z ${line// } || $line == \#* ]] && continue
    sum=${line%%  *}; rest=${line#*  }; path=${rest%%  *}; reason=${rest#*  }
    [[ $rest == *"  "* && -n ${reason// } ]] || { fail "acceptance-hashes.txt: no reason for $path"; reason=; }
    listed+="$path "
    [[ -f $root/$path ]] || { fail "$path is listed in acceptance-hashes.txt but missing"; continue; }
    actual=$(shasum -a 256 "$root/$path" | awk '{ print $1 }')
    [[ $actual == "$sum" ]] || fail "$path changed: update its hash in docs/acceptance-hashes.txt with a reason"
  done < "$manifest"
  while IFS= read -r path; do
    [[ -n $path ]] || continue
    [[ $listed == *" $path "* ]] || fail "$path is an acceptance test file not listed in docs/acceptance-hashes.txt"
  done < <(cd "$root" && find tests macos/Tests \( -type f -o -type l \) ! -name '.DS_Store' 2>/dev/null | sort)
}

for c in "${checks[@]}"; do "check_$c"; done
((failed)) || echo "check: ok (${checks[*]})"
exit $failed
