#!/usr/bin/env bash
# Release WASM binary-size gate (#122).
#
# Fails when the built WASM artifact is missing, when it grows more than
# `max_growth_pct` over the baseline in wasm_size.toml, or when it exceeds
# the hard `ceiling_bytes` cap.
#
# Usage:
#   scripts/check_wasm_size.sh [--wasm PATH] [--config PATH]
#                              [--ceiling BYTES] [--update] [--expect-fail]
#
#   --update       rewrite baseline_bytes to the current size (intended growth;
#                  commit wasm_size.toml with a justification)
#   --ceiling      override ceiling_bytes (gate self-test)
#   --expect-fail  succeed only if the gate fails (CI negative fixture)
#
# Expects the release WASM to already exist (CI builds once, then reuses).
# A missing artifact is a hard failure: the gate never passes on an absent build.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BASELINE_FILE="$ROOT_DIR/wasm_size.toml"
ARTIFACT="$ROOT_DIR/target/wasm32-unknown-unknown/release/quickie.wasm"

TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT}/target}"
CONFIG="${ROOT}/wasm_size.toml"
WASM="${TARGET_DIR}/wasm32-unknown-unknown/release/synapse_core_contract.wasm"
CEILING_OVERRIDE=""
UPDATE=0
EXPECT_FAIL=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --wasm) WASM="$2"; shift 2 ;;
    --config) CONFIG="$2"; shift 2 ;;
    --ceiling) CEILING_OVERRIDE="$2"; shift 2 ;;
    --update) UPDATE=1; shift ;;
    --expect-fail) EXPECT_FAIL=1; shift ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

# A missing artifact must fail the gate: a build that silently produced nothing
# must not clear the size stage. Name the expected path so the failure is
# attributable to the size check rather than the build.
if [[ ! -f "$WASM" ]]; then
  echo "ERROR: size gate: release WASM not found at:" >&2
  echo "  $WASM" >&2
  echo "  (would have been compared against limit file: $BASELINE_FILE)" >&2
  echo "The size gate cannot pass without a built artifact." >&2
  echo "Build it first by running the wasm build stage of 'make check'" >&2
  echo "(or 'make wasm'), then re-run this script." >&2
  exit 1
fi

# A missing budget file must fail the gate: a broken checkout or misconfigured
# path must not silently skip the size check. Name the missing path.
if [[ ! -f "$BASELINE_FILE" ]]; then
  echo "ERROR: size gate: budget file not found at:" >&2
  echo "  $BASELINE_FILE" >&2
  echo "The size gate cannot pass without wasm_size.toml." >&2
  exit 1
fi

read_baseline() {
  local key="$1"
  grep -E "^[[:space:]]*${key}[[:space:]]*=" "$BASELINE_FILE" \
    | head -n1 \
    | sed -E 's/^[^=]*=[[:space:]]*//' \
    | tr -d '"'
}

# Parse the baseline once, up front, so multi-artifact runs don't re-read the
# TOML for every artifact.
BASELINE="$(cfg baseline_bytes)"
GROWTH_PCT="$(cfg max_growth_pct)"
CEILING="${CEILING_OVERRIDE:-$(cfg ceiling_bytes)}"
LIMIT="$(cfg network_limit_bytes)"

# Check a single artifact against the already-parsed baseline.
check_artifact() {
  local wasm="$1"
  local size
  size="$(wc -c < "$wasm" | tr -d ' ')"

  echo "wasm:     $wasm"
  echo "size:     $size bytes ($(pct "$size" "$BASELINE") vs baseline $BASELINE)"
  echo "ceiling:  $CEILING bytes ($((size * 100 / CEILING))% used)"
  echo "network:  $LIMIT bytes contract_max_size_bytes ($((size * 100 / LIMIT))% used)"

  if [[ "$UPDATE" -eq 1 ]]; then
    sed -i.bak "s/^baseline_bytes[[:space:]]*=.*/baseline_bytes = $size/" "$CONFIG"
    rm -f "$CONFIG.bak"
    echo "Baseline updated: baseline_bytes = $size in $CONFIG — commit it with a reason."
    return 0
  fi

  local fail=0
  # Growth allowed: baseline * (1 + pct/100), compared in integers.
  if (( size * 100 > BASELINE * (100 + GROWTH_PCT) )); then
    echo "" >&2
    echo "REGRESSION: release WASM grew $((size - BASELINE)) bytes ($(pct "$size" "$BASELINE"))," >&2
    echo "  $BASELINE -> $size bytes; allowed growth is +$GROWTH_PCT% (max $((BASELINE * (100 + GROWTH_PCT) / 100)) bytes)." >&2
    echo "  check: max_growth_pct (wasm_size.toml)" >&2
    echo "  wasm:  $wasm" >&2
    echo "  size:  $size bytes" >&2
    echo "  limit: $((BASELINE * (100 + GROWTH_PCT) / 100)) bytes (baseline_bytes=$BASELINE, max_growth_pct=$GROWTH_PCT)" >&2
    fail=1
  fi
  if (( size > CEILING )); then
    echo "" >&2
    echo "CEILING: release WASM is $size bytes, $((size - CEILING)) bytes over the" >&2
    echo "  $CEILING-byte ceiling (network limit $LIMIT). Upgrades in place are at risk;" >&2
    echo "  see README.md 'deploy fresh instead of upgrade' and COST_MODEL.md §13." >&2
    echo "  check: ceiling_bytes (wasm_size.toml)" >&2
    echo "  wasm:  $wasm" >&2
    echo "  size:  $size bytes" >&2
    echo "  limit: $CEILING bytes" >&2
    fail=1
  fi

  if [[ "$fail" -eq 1 ]]; then
    echo "" >&2
    echo "If the growth is intended, run 'scripts/check_wasm_size.sh --update' and" >&2
    echo "commit wasm_size.toml, stating the reason in the PR (COST_MODEL.md §13)." >&2
    return 1
  fi
  echo "OK: release WASM within growth budget and ceiling."
  return 0
}

if [[ -z "$baseline_bytes" || -z "$max_growth_pct" || -z "$ceiling_bytes" ]]; then
  echo "error: could not parse baseline from $BASELINE_FILE" >&2
  exit 1
fi

FAIL=0
if ! check_artifact "$WASM"; then
  FAIL=1
fi

if (( actual_bytes > ceiling_bytes )); then
  echo "error: WASM exceeds the hard ceiling (${actual_bytes} > ${ceiling_bytes})" >&2
  status=1
fi

if [[ "$FAIL" -eq 1 ]]; then
  exit 1
fi
exit 0
