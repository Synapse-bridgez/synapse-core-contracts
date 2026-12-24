#!/usr/bin/env bash
# diff_profiles.sh — differential test between the `release` and
# `release-with-logs` Cargo profiles (issue #131); `--verbose` per-key output
# added by issue #592.
#
# Builds the test binary under each profile, records the behaviour trace
# produced by `test_profile_diff::profile_diff_emit_trace` (every entry
# point's return value, emitted events and resulting ledger state; see
# src/test_profile_diff.rs), and fails if the two traces differ.
#
# Usage:
#   scripts/diff_profiles.sh [--self-test] [--verbose]
#
# Flags may appear in any order and combination:
#   --self-test  adds a deliberately divergent fixture; exit 1 if NOT detected
#   --verbose    additionally prints one `verbose: key=...` line per differing
#                key on divergence, showing both sides' exact trace lines
#
# Env:
#   TRACE_DIR  where to keep the trace files (default: a fresh temp dir)

set -euo pipefail

usage() {
  echo "usage: scripts/diff_profiles.sh [--self-test] [--verbose]" >&2
}

if [[ $# -ne 2 ]]; then
  echo "Usage: diff_profiles.sh <profile-a> <profile-b>" >&2
  exit 2
fi

mode="compare"
verbose=0
for arg in "$@"; do
  case "$arg" in
    --self-test) mode="self-test" ;;
    --verbose) verbose=1 ;;
    *) usage; exit 2 ;;
  esac
done

fixture=0
[[ "$mode" == "self-test" ]] && fixture=1

# Exact-line lookup of `key` in a trace file: prints the full matching trace
# line, or `<missing>` when the key is absent on that side. Lines are compared
# for whole-string equality, never as grep patterns, so keys containing regex
# metacharacters (`[`, `*`, `+`, …) are matched literally.
trace_lookup() {
  local file="$1" key="$2" line
  while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" == "$key" ]]; then
      printf '%s\n' "$line"
      return 0
    fi
  done < "$file"
  printf '%s\n' '<missing>'
}

trace_dir="${TRACE_DIR:-$(mktemp -d)}"
mkdir -p "$trace_dir"

for profile in release release-with-logs; do
  out="$trace_dir/$profile.trace"
  rm -f "$out"
  echo "── $profile: recording behaviour trace → $out"
  SYNAPSE_PROFILE_TRACE_OUT="$out" SYNAPSE_PROFILE_DIFF_FIXTURE="$fixture" \
    cargo test --profile "$profile" --lib -- --exact \
      test_profile_diff::profile_diff_emit_trace
  if [[ ! -s "$out" ]]; then
    echo "error: $profile produced no trace (did the test filter match?)" >&2
    exit 1
  fi
done

a="$trace_dir/release.trace"
b="$trace_dir/release-with-logs.trace"
echo "── comparing $(grep -c '^#' "$a") recorded invocations"

# Collect differing keys (lines present in only one trace, or with differing
# values) and print one labelled line per key, sorted for stable diffs.
diff_keys=$(diff --unchanged-line-format='' \
  --old-line-format='%L' --new-line-format='%L' "$a" "$b" \
  | sed -E 's/^[+-]//' | sort -u || true)

# Track whether any difference was actually printed so we can exit non-zero
# when the diff is non-empty, regardless of which code path produced output.
found_diff=0

if [[ -z "$diff_keys" ]]; then
  if [[ "$mode" == "self-test" ]]; then
    echo "SELF-TEST FAILED: the injected debug_assertions divergence was not detected." >&2
    exit 1
  fi
  echo "OK: release and release-with-logs behave identically."
else
  echo "── differing keys (grouped by source file):"
  while IFS= read -r key; do
    [[ -z "$key" ]] && continue
    va=$(grep -F -- "$key" "$a" | head -n1 || true)
    vb=$(grep -F -- "$key" "$b" | head -n1 || true)
    echo "  key: $key"
    echo "    $a: ${va:-<missing>}"
    echo "    $b: ${vb:-<missing>}"
    found_diff=1
  done <<< "$diff_keys"
  if [[ "$verbose" == "1" ]]; then
    # One line per differing key with both sides' exact trace-line content.
    while IFS= read -r key; do
      [[ -z "$key" ]] && continue
      printf 'verbose: key=%s release=%s release-with-logs=%s\n' \
        "$key" "$(trace_lookup "$a" "$key")" "$(trace_lookup "$b" "$key")"
    done <<< "$diff_keys"
  fi
  if [[ "$mode" == "self-test" ]]; then
    echo "SELF-TEST OK: the injected divergence was detected (diff above is expected)."
    exit 0
  fi
  echo "DIVERGENCE: observable behaviour differs between release and release-with-logs." >&2
  echo "Something in the contract depends on debug-assertions; see the diff above." >&2
  exit 1
fi

# If diff_keys was non-empty but every line was blank (edge case), still exit 1.
if [[ "$found_diff" -ne 0 ]]; then
  exit 1
fi
