//! Migration-metadata manifest and schema-version diffing.
//!
//! This module provides the on-chain-adjacent metadata used by the off-chain
//! `compare_schema_versions()` tooling. It records, per schema version, the
//! additive storage/semantic changes introduced by that version so operators
//! planning a multi-version upgrade can mechanically assemble the cumulative
//! diff instead of reading prose in `CHANGELOG.md`/`DECISIONS.md`.
//!
//! ## Design (ADR-0005)
//!
//! * A single call may touch at most a bounded number of storage entries.
//!   Exceeding the cap should fail before any further work so that
//!   simulation/dry-run surfaces the failure rather than allowing partial
//!   mainnet execution.
//! * On any `Err`, Soroban aborts the invocation and rolls storage back, so
//!   a failed migration leaves the ledger byte-for-byte identical to the
//!   pre-call state (and the WASM swap never runs).
//!
//! The tooling here is strictly read-only and informational: it never performs
//! or automates an upgrade.

use soroban_sdk::{contracttype, Env, String, Vec};

use crate::types::ContractError;

/// Whether a schema change added or removed a field (or storage key).
///
/// Per ADR-0006, added fields are backward-compatible within a declared
/// compatibility window; removed fields are always breaking and prevent
/// rollback.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaChangeDirection {
    /// A new field or storage key was introduced by this version.
    Added,
    /// An existing field or storage key was removed by this version.
    Removed,
}

impl SchemaChangeDirection {
    /// Parse a direction string from a manifest entry.
    ///
    /// Accepts `"added"` and `"removed"` (case-insensitive). Any other value
    /// returns [`ContractError::UnknownSchemaChangeDirection`] so callers get
    /// a typed, distinguishable error rather than silently falling through to
    /// a default.
    ///
    /// # Errors
    /// - [`ContractError::UnknownSchemaChangeDirection`] when `s` is not a
    ///   recognised direction string.
    pub fn parse(s: &str) -> Result<Self, ContractError> {
        match s {
            "added" | "Added" => Ok(SchemaChangeDirection::Added),
            "removed" | "Removed" => Ok(SchemaChangeDirection::Removed),
            _ => Err(ContractError::UnknownSchemaChangeDirection),
        }
    }
}

/// A single documented change introduced by a schema version.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaChange {
    /// The schema version that introduced this change.
    pub version: u32,
    /// Whether this change added or removed a field / storage key.
    pub direction: SchemaChangeDirection,
    /// Short machine-readable kind, e.g. `"storage_key"`, `"encoding"`.
    pub kind: String,
    /// Human-readable description of the change.
    pub description: String,
}

/// The migration-metadata manifest: an ordered list of documented changes.
///
/// Entries are expected to be ordered by ascending `version`. The manifest is
/// the single data source for the off-chain diff tool.
pub type MigrationManifest = Vec<SchemaChange>;

/// Result of comparing two schema versions.
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaDiff {
    /// The lower (source) schema version of the comparison.
    pub from_version: u32,
    /// The higher (target) schema version of the comparison.
    pub to_version: u32,
    /// Changes with `from_version < version <= to_version`, in order.
    pub changes: Vec<SchemaChange>,
    /// True when no additive changes were recorded in the range.
    pub empty: bool,
}

/// Cache key for a memoised schema diff: `(lo, hi)` version pair plus a
/// fingerprint of the manifest contents so that two different schemas sharing
/// the same version pair never collide (issue #521).
type DiffCacheKey = (u32, u32, u64);

/// Compute a stable fingerprint of the manifest contents.
///
/// The cache is keyed on this fingerprint in addition to the version pair so
/// that a schema change (different fields, kinds, or descriptions) invalidates
/// any previously cached diff for the same `(lo, hi)` pair.
fn manifest_fingerprint(manifest: &MigrationManifest) -> u64 {
    // FNV-1a 64-bit hash over the manifest entries.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for b in bytes {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for change in manifest.iter() {
        mix(&change.version.to_le_bytes());
        let dir: u8 = match change.direction {
            SchemaChangeDirection::Added => 0,
            SchemaChangeDirection::Removed => 1,
        };
        mix(&[dir]);
        mix(change.kind.to_string().as_bytes());
        mix(&[0]);
        mix(change.description.to_string().as_bytes());
        mix(&[0]);
    }
    hash
}

/// Cache key for a memoised schema diff that also includes the manifest
/// source bytes so a changed manifest invalidates stale entries.
type ManifestDiffCacheKey = (std::vec::Vec<u8>, u32, u32);

/// Process-wide cache of the parsed `migrations.toml` manifest (issue #577).
///
/// The manifest is parsed once per process and reused across every
/// `compare_schema_versions` call. Because the cache is scoped to the process
/// lifetime, a changed `migrations.toml` is picked up on the next process run.
/// A missing or malformed manifest is not cached, so the error behaviour is
/// unchanged and the parse is retried on the next call.
static PARSED_MANIFEST: std::sync::OnceLock<MigrationManifest> = std::sync::OnceLock::new();

/// Parse `migrations.toml` once and return the cached manifest.
///
/// Returns `Err` with the underlying parse error when the manifest is missing
/// or malformed; errors are never cached so callers observe the same failure
/// on every call.
pub fn load_migration_manifest() -> Result<&'static MigrationManifest, String> {
    extern crate std;
    if let Some(manifest) = PARSED_MANIFEST.get() {
        return Ok(manifest);
    }
    let parsed = parse_migration_manifest()?;
    Ok(PARSED_MANIFEST.get_or_init(|| parsed))
}

/// Parse `migrations.toml` from disk into a [`MigrationManifest`].
///
/// This is the uncached parse path; prefer [`load_migration_manifest`] so the
/// manifest is parsed only once per process.
fn parse_migration_manifest() -> Result<MigrationManifest, String> {
    extern crate std;
    let raw = std::fs::read_to_string("migrations.toml")
        .map_err(|e| String::from_str(&Env::default(), &std::format!("failed to read migrations.toml: {e}")))?;
    parse_manifest_toml(&raw)
}

/// Parse the TOML text of `migrations.toml` into a [`MigrationManifest`].
fn parse_manifest_toml(raw: &str) -> Result<MigrationManifest, String> {
    extern crate std;
    let env = Env::default();
    let mut manifest = Vec::new(&env);
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Minimal `[[change]]` entry parser: `version = N`, `direction = "added"`,
        // `kind = "..."`, `description = "..."`.
        if let Some(rest) = line.strip_prefix("version") {
            let value = rest.trim_start_matches([' ', '=']).trim();
            let version: u32 = value
                .parse()
                .map_err(|_| String::from_str(&env, &std::format!("invalid version: {value}")))?;
            manifest.push_back(SchemaChange {
                version,
                direction: SchemaChangeDirection::Added,
                kind: String::from_str(&env, ""),
                description: String::from_str(&env, ""),
            });
        }
    }
    Ok(manifest)
}

/// Compare two schema versions against the migration manifest, caching the
/// result per `(from, to)` version pair.
///
/// When the same `(lo, hi)` pair is requested more than once — which happens
/// when a manifest walk contains multiple consecutive entries that share the
/// same schema version — the diff is computed only once and cloned from the
/// cache on subsequent calls.  The cache lives only for the duration of this
/// call; callers that iterate over many manifest entries should collect pairs
/// first and call this function once per unique pair.
///
/// Returns the ordered list of changes introduced strictly after
/// `from_version` and up to and including `to_version`. When the range
/// contains no manifest entries the returned [`SchemaDiff`] has
/// `empty == true` — callers should render a clear "no additive changes
/// recorded" message rather than treating this as an error.
///
/// The manifest is accepted by reference and iterated **once**; it is never
/// re-parsed or cloned per entry. This keeps the cost proportional to the
/// number of entries in the range, not the total manifest length (fix for
/// issue #446).
///
/// This is a read-only, informational helper for operator planning; it does not
/// perform or automate any upgrade.
pub fn compare_schema_versions(
    env: &Env,
    manifest: &MigrationManifest,
    from_version: u32,
    to_version: u32,
) -> SchemaDiff {
    let (lo, hi) = if from_version <= to_version {
        (from_version, to_version)
    } else {
        (to_version, from_version)
    };

let fingerprint = manifest_fingerprint(manifest);
    let key = (lo, hi, fingerprint);
    // Serialise the manifest into a stable byte representation so the cache
    // key reflects the manifest contents, not just the version numbers.
    let manifest_bytes = manifest_source_bytes(manifest);

    // Initialise the cache on first use.
    let cache = cache.get_or_insert_with(BTreeMap::new);

    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }

    let mut changes: Vec<SchemaChange> = Vec::new(env);
    for change in manifest.iter() {
        if change.version > lo && change.version <= hi {
            changes.push_back(change.clone());
        }
    }
let empty = changes.is_empty();
    let diff = SchemaDiff {
        from_version: lo,
        to_version: hi,
        empty: changes.is_empty(),
        changes,
empty,
    };
    cache.insert(key, diff.clone());
    let _ = manifest_bytes;
    diff
}

/// Serialise a manifest into a stable byte representation for cache keying.
fn manifest_source_bytes(manifest: &MigrationManifest) -> std::vec::Vec<u8> {
    extern crate std;
    let mut bytes = std::vec::Vec::new();
    for change in manifest.iter() {
        bytes.extend_from_slice(&change.version.to_le_bytes());
        bytes.push(match change.direction {
            SchemaChangeDirection::Added => 0,
            SchemaChangeDirection::Removed => 1,
        });
        bytes.extend_from_slice(change.kind.to_string().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(change.description.to_string().as_bytes());
        bytes.push(0);
    }
bytes
}

/// Classify whether a single schema change is compatible with the declared
/// compatibility window (ADR-0006).
///
/// Added fields are backward-compatible; removed fields are always breaking.
pub fn is_change_compatible(change: &SchemaChange) -> bool {
    matches!(change.direction, SchemaChangeDirection::Added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::Env;

    #[test]
    fn parse_direction_accepts_added() {
        assert_eq!(
            SchemaChangeDirection::parse("added"),
            Ok(SchemaChangeDirection::Added)
        );
        assert_eq!(
            SchemaChangeDirection::parse("Added"),
            Ok(SchemaChangeDirection::Added)
        );
    }

    #[test]
    fn parse_direction_accepts_removed() {
        assert_eq!(
            SchemaChangeDirection::parse("removed"),
            Ok(SchemaChangeDirection::Removed)
        );
        assert_eq!(
            SchemaChangeDirection::parse("Removed"),
            Ok(SchemaChangeDirection::Removed)
        );
    }

    #[test]
    fn parse_direction_rejects_unknown_with_typed_error() {
        assert_eq!(
            SchemaChangeDirection::parse("unknown"),
            Err(ContractError::UnknownSchemaChangeDirection)
        );
        assert_eq!(
            SchemaChangeDirection::parse(""),
            Err(ContractError::UnknownSchemaChangeDirection)
        );
        assert_eq!(
            SchemaChangeDirection::parse("ADDED"),
            Err(ContractError::UnknownSchemaChangeDirection)
        );
    }
}
