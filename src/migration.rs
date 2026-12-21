//! Migration metadata, schema-version diffing and the pre-upgrade snapshot.
//!
//! ## Design (ADR-0005)
//!
//! * Each `migration_id` maps to exactly one transformation shipped in this
//!   WASM. Unknown ids fail closed with [`ContractError::UnknownMigration`].
//! * A single call may touch at most [`MAX_MIGRATION_STORAGE_TOUCHES`]
//!   storage entries. Exceeding the cap fails with
//!   [`ContractError::MigrationFailed`] before any further work, so
//!   simulation/dry-run surfaces the failure rather than partial mainnet
//!   execution.
//! * Migrations larger than one call require a resumable multi-call state
//!   machine; that is out of scope for v1 and must be designed per ADR-0005
//!   before any production migration that would exceed the bound.
//! * On any `Err`, Soroban aborts the invocation and rolls storage back, so a
//!   failed migration leaves the ledger byte-for-byte identical to the
//!   pre-call state (and the WASM swap never runs).
//!
//! ## Snapshot capture (issue #625)
//!
//! [`UpgradeSnapshot::capture`] is the fail-closed pre-flight of every upgrade
//! path: it reads the live WASM hash and the recorded schema version and
//! stamps the current ledger sequence. Both reads can legitimately miss — a
//! contract whose upgrade bookkeeping was never seeded, or whose schema
//! version key predates the versioned-upgrade guard — and a snapshot built
//! from defaults would silently describe a rollback target that never existed.
//! Capture therefore returns `Result<UpgradeSnapshot, ContractError>` and
//! reports a miss with the typed [`ContractError::SnapshotUnavailable`] (ADR-0005
//! failure case: "wasm hash/schema version unavailable"), so callers abort
//! before any storage write or WASM swap instead of recording an
//! uninterpretable snapshot.
//!
//! ## Reversibility (issue #314 / #102)
//!
//! A rollback restores the previous WASM hash and schema version; it can only
//! be sound when the recorded upgrade did not rewrite storage. Structural
//! schema changes cannot be reverted by restoring the previous WASM, so
//! [`MigrationRegistry::is_reversible`] classifies an upgrade as reversible
//! only when no migration touched storage, and `rollback_upgrade` refuses the
//! remainder with [`ContractError::UpgradeNotReversible`].
//!
//! The tooling here is otherwise strictly read-only and informational: it
//! never performs or automates an upgrade.

use soroban_sdk::{contracttype, BytesN, Env, String, Vec};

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

/// The manifest shipped in this WASM: the additive changes recorded for the
/// schema versions this build understands.
///
/// Keep in lockstep with `migrations.toml` (the CI schema check asserts that
/// `SCHEMA_VERSION` has an exact `[[migrations]]` entry there) and with
/// `CHANGELOG.md`/`DECISIONS.md`.
pub fn shipped_manifest(env: &Env) -> MigrationManifest {
    let mut manifest = Vec::new(env);
    manifest.push_back(SchemaChange {
        version: 1,
        kind: String::from_str(env, "baseline"),
        description: String::from_str(
            env,
            "Initial transaction registry layout: transaction records, status index, \
             idempotency guards, relay signer set, param registry and upgrade bookkeeping.",
        ),
    });
    manifest
}

/// Compare two schema versions against the migration manifest.
///
/// Returns the ordered list of changes introduced strictly after `from_version`
/// and up to and including `to_version`. When the range contains no manifest
/// entries the returned [`SchemaDiff`] has `empty == true` and an empty
/// `changes` list — callers should render a clear "no additive changes
/// recorded" message rather than treating this as an error. The direction of
/// the comparison is irrelevant: the diff always spans the two versions.
///
/// This is a read-only, informational helper for operator planning; it does
/// not perform or automate an upgrade.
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
    /// Capture the current pre-upgrade state into a snapshot.
    ///
    /// Reads the live WASM hash and the recorded schema version from storage
    /// and stamps the current ledger sequence. Cheap: a constant number of
    /// reads.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError::SnapshotUnavailable`] when either read misses
    /// (ADR-0005: the wasm hash or schema version is unavailable). Missing
    /// bookkeeping means a rollback target cannot be interpreted, so the
    /// caller must abort before touching storage or swapping the WASM rather
    /// than persist a snapshot built from defaults. The success-path values
    /// are exactly the three fields described above; nothing else is derived.
    pub fn capture(env: &Env) -> Result<Self, ContractError> {
        let wasm_hash = StorageClient::get_wasm_hash(env)
            .ok_or(ContractError::SnapshotUnavailable)?;
        let schema_version = StorageClient::get_schema_version(env)
            .ok_or(ContractError::SnapshotUnavailable)?;
        Ok(Self {
            wasm_hash,
            schema_version,
            captured_at_ledger: env.ledger().sequence(),
        })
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
    ///
    /// Call this immediately before swapping the WASM. Fails exactly when
    /// [`UpgradeSnapshot::capture`] fails, and in that case persists nothing.
    pub fn capture_and_store(env: &Env) -> Result<Self, ContractError> {
        let snapshot = Self::capture(env)?;
        snapshot.store(env);
        Ok(snapshot)
    }
}

/// Registry of the migration routines shipped in this WASM.
pub struct MigrationRegistry;

impl MigrationRegistry {
    /// Read-only check that `migration_id` is a registered routine shipped in
    /// this WASM. Performs no storage writes and emits no events, so it is
    /// safe to call from dry-run surfaces such as `simulate_upgrade`.
    ///
    /// Returns `Ok(())` when the id is known, otherwise
    /// [`ContractError::UnknownMigration`].
    pub fn is_registered(migration_id: u32) -> Result<(), ContractError> {
        match migration_id {
            MIGRATION_NOOP | MIGRATION_WRITE_MARKER | MIGRATION_FAIL_AFTER_WRITE => Ok(()),
            _ => Err(ContractError::UnknownMigration),
        }
    }

    /// Whether the recorded upgrade is reversible by restoring the previous
    /// WASM hash: only upgrades that ran no storage-touching migration are.
    pub fn is_reversible(env: &Env) -> bool {
        !StorageClient::last_upgrade_migrated(env)
    }

    fn assert_within_bound(planned_touches: u32) -> Result<(), ContractError> {
        if planned_touches > MAX_MIGRATION_STORAGE_TOUCHES {
            return Err(ContractError::MigrationFailed);
        }
        Ok(())
    }

    /// Dispatch `migration_id` to its routine.
    ///
    /// Returns the number of storage touches performed (for audit and for the
    /// `migrate` event consumers). Every routine runs inside the caller's
    /// invocation, so any `Err` aborts the whole upgrade: the marker write of
    /// the deliberately failing routine is rolled back with everything else,
    /// which is exactly the atomic-revert property asserted by
    /// `src/test_upgrade_safety.rs`.
    pub fn run(env: &Env, migration_id: u32) -> Result<u32, ContractError> {
        Self::is_registered(migration_id)?;

        let planned_touches = match migration_id {
            MIGRATION_NOOP => 0,
            MIGRATION_WRITE_MARKER | MIGRATION_FAIL_AFTER_WRITE => MARKER_TOUCHES,
            _ => unreachable!("is_registered filters every other id"),
        };
        Self::assert_within_bound(planned_touches)?;

        match migration_id {
            MIGRATION_NOOP => Ok(0),
            MIGRATION_WRITE_MARKER | MIGRATION_FAIL_AFTER_WRITE => {
                StorageClient::set_migration_marker(env, migration_id);
                StorageClient::add_migration_touches(env, MARKER_TOUCHES);
                StorageClient::set_last_upgrade_migrated(env, true);
                if migration_id == MIGRATION_FAIL_AFTER_WRITE {
                    // Deliberate post-write failure: proves the host rolls the
                    // marker write back together with the aborted invocation.
                    return Err(ContractError::MigrationFailed);
                }
                Ok(MARKER_TOUCHES)
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compare_schema_versions, shipped_manifest, MigrationRegistry, MIGRATION_FAIL_AFTER_WRITE,
        MIGRATION_NOOP, MIGRATION_WRITE_MARKER,
    };
    use crate::storage::StorageClient;
    use crate::types::ContractError;
    use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

    fn seeded(env: &Env) -> BytesN<32> {
        let hash = BytesN::from_array(env, &[0x11u8; 32]);
        StorageClient::set_current_wasm_hash(env, &hash);
        StorageClient::set_schema_version(env, crate::types::SCHEMA_VERSION);
        hash
    }

    #[test]
    fn capture_returns_the_live_state_on_success() {
        let env = Env::default();
        let hash = seeded(&env);
        let snapshot = crate::migration::UpgradeSnapshot::capture(&env).expect("snapshot");
        assert_eq!(snapshot.wasm_hash, hash);
        assert_eq!(snapshot.schema_version, crate::types::SCHEMA_VERSION);
        assert_eq!(
            snapshot.captured_at_ledger,
            env.ledger().sequence(),
            "capture stamps the current ledger sequence"
        );
    }

    #[test]
    fn capture_fails_closed_when_bookkeeping_is_missing() {
        // Issue #625: no WASM hash and no schema version recorded, so the
        // snapshot cannot be interpreted and must surface the typed error.
        let env = Env::default();
        assert_eq!(
            crate::migration::UpgradeSnapshot::capture(&env),
            Err(ContractError::SnapshotUnavailable)
        );
        assert!(crate::migration::UpgradeSnapshot::load(&env).is_none());
    }

    #[test]
    fn capture_and_store_persists_only_successful_captures() {
        let env = Env::default();
        assert_eq!(
            crate::migration::UpgradeSnapshot::capture_and_store(&env),
            Err(ContractError::SnapshotUnavailable)
        );
        assert!(crate::migration::UpgradeSnapshot::load(&env).is_none());

        seeded(&env);
        let stored = crate::migration::UpgradeSnapshot::capture_and_store(&env).expect("stored");
        assert_eq!(
            crate::migration::UpgradeSnapshot::load(&env),
            Some(stored.clone())
        );
    }

    #[test]
    fn schema_diff_spans_the_requested_range_only() {
        let env = Env::default();
        let manifest = shipped_manifest(&env);
        let empty = compare_schema_versions(&env, &manifest, 2, 9);
        assert!(empty.empty);
        assert_eq!(empty.changes.len(), 0);

        let spanning = compare_schema_versions(&env, &manifest, 0, 1);
        assert!(!spanning.empty);
        assert_eq!(spanning.changes.len(), 1);
        assert_eq!(spanning.from_version, 0);
        assert_eq!(spanning.to_version, 1);
    }

    #[test]
    fn registry_rejects_unknown_ids_and_runs_known_ones() {
        let env = Env::default();
        assert_eq!(MigrationRegistry::is_registered(999_999), Err(ContractError::UnknownMigration));
        assert!(MigrationRegistry::is_registered(MIGRATION_NOOP).is_ok());
        assert_eq!(MigrationRegistry::run(&env, MIGRATION_NOOP), Ok(0));
        assert!(!StorageClient::last_upgrade_migrated(&env));

        assert_eq!(
            MigrationRegistry::run(&env, MIGRATION_FAIL_AFTER_WRITE),
            Err(ContractError::MigrationFailed)
        );
        assert!(
            StorageClient::get_migration_marker(&env).is_none(),
            "the aborted invocation must roll the marker write back"
        );
        assert!(!StorageClient::last_upgrade_migrated(&env));

        assert_eq!(
            MigrationRegistry::run(&env, MIGRATION_WRITE_MARKER),
            Ok(2)
        );
        assert_eq!(
            StorageClient::get_migration_marker(&env),
            Some(MIGRATION_WRITE_MARKER)
        );
        assert!(StorageClient::last_upgrade_migrated(&env));
        assert!(!MigrationRegistry::is_reversible(&env));
    }

    #[test]
    fn snapshot_fields_round_trip_through_storage() {
        let env = Env::default();
        let snapshot = crate::migration::UpgradeSnapshot {
            wasm_hash: seeded(&env),
            schema_version: crate::types::SCHEMA_VERSION,
            captured_at_ledger: env.ledger().sequence(),
        };
        let _ = Address::generate(&env);
        snapshot.store(&env);
        assert_eq!(crate::migration::UpgradeSnapshot::load(&env), Some(snapshot));
    }
}
