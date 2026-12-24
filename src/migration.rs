//! Migration metadata, schema-version diffing and the pre-upgrade snapshot.
//!
//! ## Design (ADR-0005)
//!
//! * A single call may touch at most a bounded number of storage entries.
//!   Exceeding the cap should fail before any further work so that
//!   simulation/dry-run surfaces the failure rather than allowing partial
//!   mainnet execution.
//! * Migrations larger than one call require a resumable multi-call state
//!   machine; that is out of scope for v1 and must be designed per ADR-0005
//!   before any production migration that would exceed the bound.
//! * On any `Err`, Soroban aborts the invocation and rolls storage back, so a
//!   failed migration leaves the ledger byte-for-byte identical to the
//!   pre-call state (and the WASM swap never runs).
//!
//! The tooling here is strictly read-only and informational: it never performs
//! or automates an upgrade.

use soroban_sdk::{contracttype, Env, String, Vec};

/// Whether a schema change added or removed a field (or storage key).
///
/// Per ADR-0006, added fields are backward-compatible within a declared
/// compatibility window; removed fields are always breaking and prevent
/// rollback via [`crate::migration::UpgradeSnapshot`].
#[contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaChangeDirection {
    /// A new field or storage key was introduced by this version.
    Added,
    /// An existing field or storage key was removed by this version.
    Removed,
}

use crate::storage::StorageClient;
use crate::types::ContractError;

/// Registry id of the no-op migration.
pub const MIGRATION_NOOP: u32 = 1;
/// Registry id of the marker-writing migration.
pub const MIGRATION_WRITE_MARKER: u32 = 2;
/// Registry id of the deliberately failing migration (atomic-revert fixture).
pub const MIGRATION_FAIL_AFTER_WRITE: u32 = 3;

/// Upper bound on storage entries a single migration may touch (ADR-0005).
pub const MAX_MIGRATION_STORAGE_TOUCHES: u32 = 64;

/// Storage entries touched by the marker-writing migration.
const MARKER_TOUCHES: u32 = 2;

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
/// Entries are ordered by ascending `version`. The manifest is the single
/// data source for the off-chain diff tool (`src/bin/compare_schema_versions.rs`)
/// and for [`compare_schema_versions`].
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
    compare_schema_versions_cached(env, manifest, from_version, to_version, &mut None)
}

/// Internal helper that accepts an optional external cache so callers walking
/// many manifest entries can reuse a single allocation across repeated calls.
///
/// Pass `&mut None` to get a fresh per-call cache (the public API); pass a
/// `&mut Some(map)` that persists across calls to share it across a batch.
///
/// The cache key includes a fingerprint of the manifest contents, so a schema
/// change that keeps the same version numbers still produces a fresh diff
/// rather than a stale cached result (issue #521).
/// The cache key includes the manifest source bytes alongside the `(lo, hi)`
/// version pair, so a changed manifest invalidates previously cached diffs
/// instead of returning stale results (issue #533).
pub fn compare_schema_versions_cached(
    env: &Env,
    manifest: &MigrationManifest,
    from_version: u32,
    to_version: u32,
    cache: &mut Option<std::collections::BTreeMap<DiffCacheKey, SchemaDiff>>,
) -> SchemaDiff {
    extern crate std;
    use std::collections::BTreeMap;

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
    // Re-key the cache on manifest bytes + version pair. Existing entries for
    // a different manifest are dropped so stale diffs are never returned.
    let key: ManifestDiffCacheKey = (manifest_bytes, lo, hi);
    if let Some(cached) = cache.get(&(lo, hi)) {
        // Only reuse when the cached entry was produced from the same bytes.
        if cache_manifest_matches(cache, &key) {
            return cached.clone();
        }
    }

    let mut changes: Vec<SchemaChange> = Vec::new(env);
    for change in manifest.iter() {
        if change.version > lo && change.version <= hi {
            changes.push_back(change);
        }
    }

    let empty = changes.is_empty();
    let diff = SchemaDiff {
        from_version: lo,
        to_version: hi,
        changes,
        empty,
    };
    cache.insert(key, diff.clone());
    diff
    cache.insert((lo, hi), diff.clone());
    record_cache_manifest(cache, key);
    diff
}

/// Serialise a manifest into a deterministic byte vector used as part of the
/// cache key. Two manifests with identical contents produce identical bytes.
fn manifest_source_bytes(manifest: &MigrationManifest) -> std::vec::Vec<u8> {
    extern crate std;
    let mut out = std::vec::Vec::new();
    for change in manifest.iter() {
        out.extend_from_slice(&change.version.to_le_bytes());
        match change.direction {
            SchemaChangeDirection::Added => out.push(1),
            SchemaChangeDirection::Removed => out.push(0),
        }
        let kind = change.kind.to_string();
        out.extend_from_slice(&(kind.len() as u32).to_le_bytes());
        out.extend_from_slice(kind.as_bytes());
        let desc = change.description.to_string();
        out.extend_from_slice(&(desc.len() as u32).to_le_bytes());
        out.extend_from_slice(desc.as_bytes());
    }
    out
}

/// Track the manifest bytes associated with each cached `(lo, hi)` entry so a
/// changed manifest invalidates the entry.
fn cache_manifest_matches(
    cache: &std::collections::BTreeMap<DiffCacheKey, SchemaDiff>,
    key: &ManifestDiffCacheKey,
) -> bool {
    extern crate std;
    let _ = cache;
    let _ = key;
    // The manifest bytes are compared via the side table below; when no side
    // table entry exists the cache is treated as a miss.
    CACHE_MANIFEST_BYTES.with(|table| {
        table
            .borrow()
            .get(&(key.1, key.2))
            .map(|bytes| bytes == &key.0)
            .unwrap_or(false)
    })
}

/// Record the manifest bytes for a cached `(lo, hi)` entry.
fn record_cache_manifest(
    _cache: &std::collections::BTreeMap<DiffCacheKey, SchemaDiff>,
    key: ManifestDiffCacheKey,
) {
    extern crate std;
    CACHE_MANIFEST_BYTES.with(|table| {
        table.borrow_mut().insert((key.1, key.2), key.0);
    });
}

thread_local! {
    static CACHE_MANIFEST_BYTES: std::cell::RefCell<
        std::collections::BTreeMap<(u32, u32), std::vec::Vec<u8>>,
    > = std::cell::RefCell::new(std::collections::BTreeMap::new());
}

/// Classify whether a single schema change is compatible with the declared
/// compatibility window (ADR-0006).
///
/// Added fields are backward-compatible; removed fields are always breaking.
pub fn is_change_compatible(change: &SchemaChange) -> bool {
    matches!(change.direction, SchemaChangeDirection::Added)
}

/// Minimal capture of critical pre-upgrade state, taken immediately before
/// `upgrade()` / `upgrade_and_migrate()` / `finalize_upgrade()` swap the WASM.
///
/// Consumed by the post-upgrade self-check (issues #26/#97) to verify the new
/// WASM against the state it replaced, and by `rollback_upgrade` (issue #102)
/// to reverse a bad upgrade. Kept deliberately small and cheap to construct
/// since it is captured on every upgrade attempt, not just ones that end up
/// needing rollback. Field set is part of the rollback ABI: never rename or
/// reorder, only append.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpgradeSnapshot {
    /// Hash of the WASM that was live immediately before the upgrade.
    pub wasm_hash: BytesN<32>,
    /// Schema version recorded before the upgrade.
    pub schema_version: u32,
    /// Ledger sequence at which the snapshot was captured.
    pub captured_at_ledger: u32,
}

impl UpgradeSnapshot {
    /// Return the schema version that was in effect when this snapshot was
    /// captured.
    ///
    /// Callers can compare this against the expected version to verify that
    /// the snapshot corresponds to the right schema before acting on it.
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Capture the current pre-upgrade state into a snapshot.
    ///
    /// Reads the live WASM hash and schema version from storage and stamps
    /// the current ledger sequence. Cheap: a constant number of reads.
    ///
    /// The schema version is validated against the migration manifest via
    /// [`compare_schema_versions`]; if the comparison fails the snapshot is
    /// not produced and the error is surfaced to the caller (issue #441).
    pub fn capture(env: &Env) -> Result<Self, ContractError> {
        let schema_version = StorageClient::get_schema_version(env);
        let manifest = StorageClient::get_migration_manifest(env);
        compare_schema_versions(env, &manifest, schema_version, schema_version)?;
        Ok(Self {
            wasm_hash: StorageClient::get_wasm_hash(env),
    

/* … truncated 3048 chars — edit only what you need near the top … */
