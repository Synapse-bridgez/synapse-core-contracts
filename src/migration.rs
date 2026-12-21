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

/// Compare two schema versions against the migration manifest.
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
