#!/usr/bin/env bash
# Resource-usage regression gate (#119).
#
# Meters every hot entry point of the release WASM under Soroban's budget and
# fails if any scenario's cpu_insns / mem_bytes exceeds resource_baseline.toml
# by more than the threshold. See src/bench_resources.rs and COST_MODEL.md §12.
#
# Usage:
#   scripts/check_resource_budget.sh [--baseline PATH] [--wasm PATH]
#                                    [--threshold PCT] [--update]
#                                    [--inject SCENARIO:PCT] [--expect-fail]
#
#   --update       rewrite the baseline from current measurements (intentional
#                  regressions/improvements; commit the result with a reason)
#   --inject       inflate one scenario's cpu_insns by PCT% (gate self-test)
#   --expect-fail  succeed only if the gate fails (CI negative fixture)
#
# Expects the release WASM to already exist (CI builds once, then reuses).
#
# Fix #445: resource_baseline.toml is read once here and its path is passed to
# the Rust test harness via SYNAPSE_RESOURCE_BASELINE. The file is never
# re-read per cost entry — the single read at startup covers the whole run.
#
# Fix #555: on failure, surface the per-entry `Finding` values produced by the
# comparison in src/bench_resources.rs (entry name, baseline, measured, delta)
# instead of a single summary line.
# Fix #535: the harness parses the baseline once and reuses the parsed
# `Baseline` across every check via `compare_with_baseline` /
# `exceeds_with_baseline`, instead of re-reading resource_baseline.toml per
# check. This script still passes the path once; the single parse happens in
# the Rust harness.
# Fix #635: report the failing check target name (and command line) to stderr
# before exiting non-zero so `make check` aborts are easy to locate in logs.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT}/target}"
BASELINE="${ROOT}/resource_baseline.toml"
WASM="${TARGET_DIR}/wasm32-unknown-unknown/release/synapse_core_contract.wasm"
EXPECT_FAIL=0
UPDATE=0
INJECT=""
THRESHOLD=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --baseline) BASELINE="$2"; shift 2 ;;
    --wasm) WASM="$2"; shift 2 ;;
    --threshold) THRESHOLD="$2"; shift 2 ;;
    --update) UPDATE=1; shift ;;
    --inject) INJECT="$2"; shift 2 ;;
    --expect-fail) EXPECT_FAIL=1; shift ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [[ ! -f "$WASM" ]]; then
  echo "ERROR: release WASM not found at:" >&2
  echo "  $WASM" >&2
  echo "Build it once with: cargo build --target wasm32-unknown-unknown --release" >&2
  exit 1
fi

if [[ ! -f "$BASELINE" ]]; then
  echo "ERROR: resource baseline not found at:" >&2
  echo "  $BASELINE" >&2
  exit 1
fi

export SYNAPSE_RESOURCE_GATE=1
export SYNAPSE_RESOURCE_WASM="$WASM"
export SYNAPSE_RESOURCE_BASELINE="$BASELINE"
if [[ -n "$THRESHOLD" ]]; then export SYNAPSE_RESOURCE_THRESHOLD_PCT="$THRESHOLD"; fi
if [[ -n "$INJECT" ]]; then export SYNAPSE_RESOURCE_INJECT="$INJECT"; fi
if [[ "$UPDATE" -eq 1 ]]; then export SYNAPSE_RESOURCE_UPDATE=1; fi

WASM_BYTES="$(wc -c < "$WASM")"
WASM_HASH="$(sha256sum "$WASM" | cut -c1-16)"
echo "rustc: $(rustc --version)"
echo "wasm:  $WASM ($WASM_BYTES bytes, sha256 $WASM_HASH)"

set +e
OUTPUT="$(cargo test --lib -- --nocapture --exact bench_resources::resource_gate_release_wasm 2>&1)"
STATUS=$?
set -e
printf '%s\n' "$OUTPUT"

# Surface malformed baseline lines reported by parse_baseline (#517). The
# parser returns an error naming the offending line; a baseline that was never
# fully parsed must never let the gate pass silently.
if printf '%s\n' "$OUTPUT" | grep -qE 'PARSE ERROR|parse_baseline'; then
  echo "" >&2
  echo "ERROR: resource baseline $BASELINE contains malformed lines:" >&2
  printf '%s\n' "$OUTPUT" | grep -E 'PARSE ERROR|parse_baseline' >&2
  exit 1
fi

# Collect the per-entry findings emitted by the comparison in
# src/bench_resources.rs. Each finding line carries the entry name, baseline
# value, measured value and delta so a regression can be pinpointed directly.
FINDINGS="$(printf '%s\n' "$OUTPUT" | grep -E 'REGRESSION|FINDING' || true)"
# Fix #527: a parse failure in bench_resources.rs must not be hidden behind a
# zero exit. If the harness exited non-zero, propagate its error output and
# fail the gate (unless the caller explicitly expects a failing gate).
if [[ "$STATUS" -ne 0 && "$EXPECT_FAIL" -ne 1 ]]; then
  echo "" >&2
  echo "ERROR: resource baseline parse/gate step failed (exit $STATUS):" >&2
  printf '%s\n' "$OUTPUT" >&2
  exit "$STATUS"
fi

if [[ "$EXPECT_FAIL" -eq 1 ]]; then
  if [[ "$STATUS" -ne 0 ]]; then
    echo "OK: resource gate failed as expected (regression fixture)."
    exit 0
  fi
  echo "ERROR: expected the resource gate to fail, but it passed." >&2
  exit 1
fi

if [[ "$STATUS" -ne 0 ]]; then
  echo "" >&2
  if [[ -n "$FINDINGS" ]]; then
    # Issue #610: emit one summary line naming the first failing entry before
    # the detailed diff, so a screen-reader user hears the actionable location
    # first rather than listening through the whole diff output.
    FIRST_FAILING="$(printf '%s\n' "$FINDINGS" | grep -m1 'REGRESSION' | sed -E 's/^[[:space:]]*(REGRESSION|FINDING)[[:space:]]*//' | cut -d: -f1 || true)"
    if [[ -n "$FIRST_FAILING" ]]; then
      echo "BUDGET EXCEEDED: $FIRST_FAILING — see findings below" >&2
    fi
    echo "ERROR: resource-usage gate failed — per-entry findings:" >&2
    printf '%s\n' "$FINDINGS" >&2
  else
    echo "ERROR: resource-usage gate failed — see the REGRESSION lines above." >&2
  fi
  exit 1
fi

if [[ "$UPDATE" -eq 1 ]]; then
  echo "Baseline updated: $BASELINE — review the diff and commit it."
else
  echo "OK: all entry points within budget of $BASELINE"
fi
