#!/usr/bin/env bash
# Validates migrations.toml against the schema_version() reported by the
# release WASM. Fails the build if the reported version has no matching
# [[migrations]] entry.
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

for version in "${DECLARED_VERSIONS[@]}"; do
  if [[ "$version" == "$REPORTED_VERSION" ]]; then
    echo "ok: schema_version $REPORTED_VERSION found in $MANIFEST"
    exit 0
  fi
done

echo "error: schema_version $REPORTED_VERSION reported by release WASM has no matching entry in $MANIFEST" >&2
echo "       declared schema_version entries in $MANIFEST: ${DECLARED_VERSIONS[*]}" >&2
exit 1
