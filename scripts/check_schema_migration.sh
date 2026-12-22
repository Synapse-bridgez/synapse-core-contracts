#!/usr/bin/env bash
# Validates migrations.toml against the schema_version() reported by the
# release WASM. Fails the build if the reported version has no matching
# [[migrations]] entry.
#
# On success, prints the manifest path and a one-line pass summary to stdout
# so contributors can confirm which manifest was validated and that the script
# actually ran.
set -euo pipefail

MANIFEST="${1:-migrations.toml}"

if [[ ! -f "$MANIFEST" ]]; then
  echo "error: migration manifest not found: $MANIFEST" >&2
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

# Collect every schema_version declared in the manifest.
mapfile -t DECLARED_VERSIONS < <(
  grep -E '^[[:space:]]*schema_version[[:space:]]*=' "$MANIFEST" \
    | sed -E 's/^[[:space:]]*schema_version[[:space:]]*=[[:space:]]*([0-9]+).*/\1/'
)

if [[ ${#DECLARED_VERSIONS[@]} -eq 0 ]]; then
  echo "error: no [[migrations]] entries found in manifest: $MANIFEST" >&2
  exit 1
fi

# Check that the reported version has an entry in the manifest.
found=false
for version in "${DECLARED_VERSIONS[@]}"; do
  if [[ "$version" == "$REPORTED_VERSION" ]]; then
    found=true
    break
  fi
done

if [[ "$found" != "true" ]]; then
  echo "error: schema_version ${REPORTED_VERSION} reported by release WASM" >&2
  echo "       has no matching [[migrations]] entry in ${MANIFEST}" >&2
  echo "       declared versions: ${DECLARED_VERSIONS[*]}" >&2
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

# Success: print the manifest path and a short summary so contributors can
# confirm which manifest was validated and that the script actually ran.
echo "schema migration check passed: ${MANIFEST}"
echo "  schema_version ${REPORTED_VERSION} is documented in ${MANIFEST}"
