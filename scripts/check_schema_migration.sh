#!/usr/bin/env bash
# Usage: scripts/check_schema_migration.sh [manifest_path]
#
# Verifies that the schema_version() of the built WASM matches the latest
# schema_version documented in the migration manifest.
#
# Arguments:
#   manifest_path  Optional path to the migration manifest.
#                  Defaults to migrations.toml in the repo root.
#
# Examples:
#   scripts/check_schema_migration.sh
#   scripts/check_schema_migration.sh fixtures/ci/migrations.mismatch.toml
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST_PATH="${1:-migrations.toml}"

# Resolve relative manifest paths against the repo root so the script can be
# invoked from any working directory.
if [[ "${MANIFEST_PATH}" != /* ]]; then
  MANIFEST_PATH="${REPO_ROOT}/${MANIFEST_PATH}"
fi

# Issue #611: print the manifest path and the underlying error on any read or
# parse failure, so a contributor using a screen reader gets an actionable
# single-line message rather than a silent non-zero exit.
if [[ ! -f "$MANIFEST" ]]; then
  echo "error: migration manifest not found: $MANIFEST" >&2
  exit 1
fi
fi

echo "Checking schema migration manifest: ${MANIFEST_PATH}"

if [[ ! -f "${MANIFEST_PATH}" ]]; then
  echo "error: manifest not found: ${MANIFEST_PATH}" >&2
  exit 1
fi

# Read the manifest up front so an unreadable/unparseable file (permission
# denied, I/O error, binary garbage) fails with the resolved path and the
# underlying error text, distinct from a genuine schema mismatch below.
MANIFEST_RESOLVED="$(cd "$(dirname "$MANIFEST")" && pwd)/$(basename "$MANIFEST")"
if ! MANIFEST_READ_ERROR="$(cat "$MANIFEST" 2>&1 1>/dev/null)"; then
  echo "error: could not read migration manifest: $MANIFEST_RESOLVED" >&2
  echo "       ${MANIFEST_READ_ERROR}" >&2
  exit 1
fi

# Extract the schema_version reported by the release WASM (or override via env).
REPORTED_VERSION="${SCHEMA_VERSION:-}"
if [[ -z "$REPORTED_VERSION" ]]; then
  REPORTED_VERSION="$(cargo run --quiet --bin schema_version 2>/dev/null || true)"
fi
fi

WASM_PATH="${REPO_ROOT}/target/wasm32-unknown-unknown/release/contract.wasm"
if [[ ! -f "${WASM_PATH}" ]]; then
  echo "error: built WASM not found at ${WASM_PATH}; build the contract first" >&2
  exit 1
fi

# Extract every schema_version = N declared in the manifest. Capture any
# read/parse error and print it with the path before exiting (issue #611).
if ! DECLARED_VERSIONS="$(grep -E '^[[:space:]]*schema_version[[:space:]]*=' "${MANIFEST}" \
    | sed -E 's/^[[:space:]]*schema_version[[:space:]]*=[[:space:]]*//' \
    | tr -d '"' \
    | tr -d '[:space:]')"; then
  echo "error: failed to read schema migration manifest ${MANIFEST}: check that the file is readable and contains schema_version entries" >&2
  exit 1
fi

# Extract the latest schema_version from the manifest.
MANIFEST_VERSION="$(grep -E '^[[:space:]]*schema_version[[:space:]]*=' "${MANIFEST_PATH}" \
  | tail -n 1 \
  | sed -E 's/.*=[[:space:]]*([0-9]+).*/\1/')"

if [[ -z "${MANIFEST_VERSION}" ]]; then
  echo "error: could not determine schema_version from ${MANIFEST_PATH}" >&2
  exit 1
fi

# Extract the schema_version() reported by the built WASM.
WASM_VERSION="$(strings "${WASM_PATH}" | grep -E '^schema_version=' | tail -n 1 | sed -E 's/^schema_version=([0-9]+).*/\1/' || true)"

if [[ -z "${DECLARED_VERSIONS}" ]]; then
  echo "error: no [[migrations]] schema_version entries found in ${MANIFEST}" >&2
  exit 1
fi

if [[ -z "${WASM_VERSION}" ]]; then
  echo "error: could not determine schema_version from ${WASM_PATH}" >&2
  exit 1
fi
fi

echo "Manifest schema_version: ${MANIFEST_VERSION}"
echo "WASM schema_version:     ${WASM_VERSION}"

if [[ "${MANIFEST_VERSION}" != "${WASM_VERSION}" ]]; then
  echo "error: schema version mismatch (manifest=${MANIFEST_VERSION}, wasm=${WASM_VERSION})" >&2
  exit 1
fi

echo "ok: schema_version ${REPORTED_VERSION} is documented in ${MANIFEST}"
echo "OK: schema versions match (${MANIFEST_VERSION})"
