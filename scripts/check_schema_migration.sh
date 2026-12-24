#!/usr/bin/env bash
# Validates migrations.toml against the schema_version() reported by the
# release WASM. Fails the build if the reported version has no matching
# [[migrations]] entry.
set -euo pipefail

MANIFEST="${1:-migrations.toml}"

# Issue #611: print the manifest path and the underlying error on any read or
# parse failure, so a contributor using a screen reader gets an actionable
# single-line message rather than a silent non-zero exit.
if [[ ! -f "$MANIFEST" ]]; then
  echo "error: migration manifest not found: $MANIFEST" >&2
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

if [[ -z "$REPORTED_VERSION" ]]; then
  echo "error: could not determine schema_version() from release WASM" >&2
  echo "       manifest checked: $MANIFEST" >&2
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

if [[ -z "${DECLARED_VERSIONS}" ]]; then
  echo "error: no [[migrations]] schema_version entries found in ${MANIFEST}" >&2
  exit 1
fi

if ! grep -qx "${REPORTED_VERSION}" <<<"${DECLARED_VERSIONS}"; then
    echo "error: schema_version ${REPORTED_VERSION} reported by ${WASM}" >&2
    echo "       has no matching [[migrations]] entry in ${MANIFEST}" >&2
    echo "       declared versions: $(echo "${DECLARED_VERSIONS}" | tr '\n' ' ')" >&2
    echo "       mismatch fixture: fixtures/ci/migrations.mismatch.toml" >&2
    echo "       reproduce locally: scripts/check_schema_migration.sh fixtures/ci/migrations.mismatch.toml" >&2
    exit 1
fi

# Run the Rust migration validator so any incompatibility detail (offending
# field/direction from SchemaDiff/classify_compatibility) is surfaced instead
# of a generic failure message. The validator's stderr is captured and printed
# verbatim; its non-zero exit code is preserved.
VALIDATOR_OUTPUT=""
if ! VALIDATOR_OUTPUT="$(cargo run --quiet --bin migration_validation -- "${MANIFEST}" 2>&1)"; then
    echo "error: schema migration validation failed for ${MANIFEST}" >&2
    if [[ -n "${VALIDATOR_OUTPUT}" ]]; then
        echo "${VALIDATOR_OUTPUT}" >&2
    else
        echo "       (validator produced no diagnostic output)" >&2
    fi
    exit 1
fi

echo "ok: schema_version ${REPORTED_VERSION} is documented in ${MANIFEST}"
