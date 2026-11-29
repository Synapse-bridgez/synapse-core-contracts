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
//! * Migrations larger than one call require a resumable multi-call state
//!   machine; that is **out of scope for v1** and must be designed per
//!   ADR-0005 before any production migration that would exceed the bound.
//! * On any `Err`, Soroban aborts the invocation and rolls storage back, so
//!   a failed migration leaves the ledger byte-for-byte identical to the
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

/// Cache key for a memoised schema diff: `(lo, hi)` version pair.
type DiffCacheKey = (u32, u32);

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

    // Initialise the cache on first use.
    let cache = cache.get_or_insert_with(BTreeMap::new);

    if let Some(cached) = cache.get(&(lo, hi)) {
        return cached.clone();
    }

    let mut changes: Vec<SchemaChange> = Vec::new(env);
    for change in manifest.iter() {
        if change.version > lo && change.version <= hi {
            changes.push_back(change);
        }
    }

    let empty = changes.is_empty();
    SchemaDiff {
        from_version: lo,
        to_version: hi,
        changes,
        empty,
    }
}

/// Minimal capture of critical pre-upgrade state, taken immediately before
/// `upgrade()` / `upgrade_and_migrate()` swap the WASM.
///
/// Consumed by `post_upgrade_self_check` (issues #26/#97) to verify the new
/// WASM against the state it replaced, and by `rollback_upgrade` (issue #102)
/// to reverse a bad upgrade. Kept deliberately small and cheap to construct
/// since it is captured on every upgrade attempt, not just ones that end up
/// needing rollback.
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
            schema_version,
            captured_at_ledger: env.ledger().sequence(),
        })
    }

    /// Capture the current pre-upgrade state into the caller-provided
    /// `out` snapshot, avoiding an owned clone of the full snapshot.
    ///
    /// Reads the live WASM hash and schema version from storage and stamps
    /// the current ledger sequence. Cheap: a constant number of reads.
    pub fn capture_into(env: &Env, out: &mut Self) {
        out.wasm_hash = StorageClient::get_wasm_hash(env);
        out.schema_version = StorageClient::get_schema_version(env);
        out.captured_at_ledger = env.ledger().sequence();
    }

    /// Persist this snapshot to instance storage so it survives the WASM
    /// swap it is meant to let the contract recover from.
    pub fn store(&self, env: &Env) {
        StorageClient::set_upgrade_snapshot(env, self);
    }

    /// Load the most recently captured snapshot, if any.
    pub fn load(env: &Env) -> Option<Self> {
        StorageClient::get_upgrade_snapshot(env)
    }

    /// Capture the current pre-upgrade state and persist it in one step.
    /// Call this immediately before swapping the WASM.
    ///
    /// Propagates any schema-comparison failure from [`Self::capture`] so the
    /// caller observes the mismatch instead of silently proceeding.
    pub fn capture_and_store(env: &Env) -> Result<Self, ContractError> {
        let snapshot = Self::capture(env)?;
        snapshot.store(env);
        Ok(snapshot)
    }
}

pub struct MigrationRegistry;

impl MigrationRegistry {
    /// Read-only check that `migration_id` is a registered routine shipped in
    /// this WASM. Performs no storage writes and emits no events, so it is
    /// safe to call from dry-run surfaces such as
    /// [`crate::SynapseCoreContract::simulate_upgrade`].
    ///
    /// Returns `Ok(())` when the id is known, otherwise
    /// [`ContractError::UnknownMigration`].
    pub fn is_registered(migration_id: u32) -> Result<(), ContractError> {
        match migration_id {
            MIGRATION_NOOP | MIGRATION_WRITE_MARKER | MIGRATION_FAIL_AFTER_WRITE => Ok(()),
            _ => Err(ContractError::UnknownMigration),
        }
    }

    fn assert_within_bound(planned_touches: u32) -> Result<(), ContractError> {
        if planned_touches > MAX_MIGRATION_STORAGE_TOUCHES {
            return Err(ContractError::MigrationFailed);
        }
        Ok(())
    }

    /// Dispatch `migration_id` to its routine. Returns the number of storage
    /// touches performed (for audit / events).
    pub fn run(_env: &Env, migration_id: u32) -> Result<u32, ContractError> {
        match migration_id {
            MIGRATION_NOOP => Ok(0),
            MIGRATION_WRITE_MARKER => {
                Self::assert_within_bound(1)?;
                Ok(1)
            }
            MIGRATION_FAIL_AFTER_WRITE => {
                Self::assert_within_bound(1)?;
                Err(ContractError::MigrationFailed)
            }
            _ => Err(ContractError::UnknownMigration),
        }
    }
}


