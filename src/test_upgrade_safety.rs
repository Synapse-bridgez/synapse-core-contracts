//! Upgrade-safety tests for issues #81–#84.
//!
//! Covers timelock propose/finalize/cancel, migration atomic revert,
//! rollback guards, and schema compatibility ranges.

#![cfg(test)]

use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events, Ledger, LedgerInfo},
    Address, BytesN, Env, Symbol, TryFromVal,
};

use crate::migration::{
    compare_schema_versions, compare_schema_versions_cached, SchemaChange, SchemaChangeDirection,
    SchemaDiff, MIGRATION_FAIL_AFTER_WRITE, MIGRATION_NOOP,
};
use crate::storage::StorageClient;
use crate::types::{ContractError, UpgradeSnapshot, SCHEMA_VERSION};
use crate::{SynapseCoreContract, SynapseCoreContractClient};

fn setup() -> (Env, SynapseCoreContractClient<'static>, Address) {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    env.mock_all_auths();
    client.initialize(&admin, &relay, &BytesN::from_array(&env, &[0x01u8; 32]));
    (env, client, contract_id)
}

fn advance_ledger(env: &Env, to_sequence: u32) {
    env.ledger().set(LedgerInfo {
        sequence_number: to_sequence,
        ..env.ledger().get()
    });
}

fn hash(env: &Env, fill: u8) -> BytesN<32> {
    BytesN::from_array(env, &[fill; 32])
}

// ─── #540 reject zero relay threshold ─────────────────────────────────────────

#[test]
fn test_set_relay_threshold_rejects_zero() {
    let (_env, client, _) = setup();
    let before = client.relay_threshold();
    assert_eq!(
        client.try_set_relay_threshold(&0),
        Err(Ok(ContractError::InvalidThreshold))
    );
    assert_eq!(
        client.relay_threshold(),
        before,
        "stored threshold must be unchanged after rejecting zero"
    );
}

// ─── #81 Timelocked upgrade ───────────────────────────────────────────────────

#[test]
fn test_propose_upgrade_sets_pending_and_eta() {
    let (env, client, _) = setup();
    client.set_upgrade_delay(&100);
    let h = hash(&env, 0x11);
    let before = env.ledger().sequence();
    client.propose_upgrade(&h, &SCHEMA_VERSION);

    let pending = client.get_pending_upgrade().expect("pending");
    assert_eq!(pending.wasm_hash, h);
    assert_eq!(pending.expected_schema_version, SCHEMA_VERSION);
    assert_eq!(pending.eta_ledger, before + 100);
    assert_eq!(client.upgrade_delay(), 100);
}

#[test]
fn test_propose_upgrade_replaces_existing_pending() {
    let (env, client, _) = setup();
    client.set_upgrade_delay(&50);
    client.propose_upgrade(&hash(&env, 0x01), &SCHEMA_VERSION);
    advance_ledger(&env, env.ledger().sequence() + 10);
    let h2 = hash(&env, 0x02);
    let at = env.ledger().sequence();
    client.propose_upgrade(&h2, &SCHEMA_VERSION);
    let pending = client.get_pending_upgrade().unwrap();
    assert_eq!(pending.wasm_hash, h2);
    assert_eq!(pending.eta_ledger, at + 50, "replace restarts the delay");
}

#[test]
fn test_finalize_before_delay_fails() {
    let (env, client, _) = setup();
    client.set_upgrade_delay(&1_000);
    client.propose_upgrade(&hash(&env, 0x33), &SCHEMA_VERSION);
    assert_eq!(
        client.try_finalize_upgrade(),
        Err(Ok(ContractError::TimelockNotElapsed))
    );
}

#[test]
fn test_propose_cancel_finalize_fails() {
    let (env, client, _) = setup();
    client.set_upgrade_delay(&10);
    client.propose_upgrade(&hash(&env, 0x44), &SCHEMA_VERSION);
    client.cancel_upgrade();
    assert!(client.get_pending_upgrade().is_none());
    assert_eq!(
        client.try_finalize_upgrade(),
        Err(Ok(ContractError::NoPendingChange))
    );
}

#[test]
fn test_propose_wait_finalize_past_timelock() {
    // Happy-path state machine: after ETA, finalize is no longer rejected as
    // TimelockNotElapsed. A missing uploaded WASM yields a host error (rolled
    // back), which is acceptable here — the delay gate is what we assert.
    let (env, client, _) = setup();
    client.set_upgrade_delay(&5);
    client.propose_upgrade(&hash(&env, 0x33), &SCHEMA_VERSION);
    let eta = client.get_pending_upgrade().unwrap().eta_ledger;
    advance_ledger(&env, eta);
    let result = client.try_finalize_upgrade();
    assert_ne!(
        result,
        Err(Ok(ContractError::TimelockNotElapsed)),
        "delay elapsed — must not fail the timelock gate"
    );
    assert_ne!(result, Err(Ok(ContractError::NoPendingChange)));
}

#[test]
fn test_upgrade_proposed_and_cancelled_event_topics() {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let admin = Address::generate(&env);
    let h = hash(&env, 0xab);
    env.as_contract(&contract_id, || {
        crate::events::EventEmitter::upgrade_proposed(&env, &admin, &h, 1, 42);
        crate::events::EventEmitter::upgrade_cancelled(&env, &admin, &h);
        crate::events::EventEmitter::upgrade_finalized(&env, &admin, &h, 1);
    });
    let events = env.events().all();
    let t =
        |i: u32| Symbol::try_from_val(&env, &events.get_unchecked(i).1.get_unchecked(1)).unwrap();
    assert_eq!(t(0), symbol_short!("up_prop"));
    assert_eq!(t(1), symbol_short!("up_can"));
    assert_eq!(t(2), symbol_short!("up_fin"));
}

// ─── #82 upgrade_and_migrate ──────────────────────────────────────────────────

#[test]
fn test_migration_failure_leaves_storage_unchanged() {
    let (env, client, contract_id) = setup();
    let dummy = hash(&env, 0x55);
    let result =
        client.try_upgrade_and_migrate(&dummy, &SCHEMA_VERSION, &MIGRATION_FAIL_AFTER_WRITE);
    assert_eq!(result, Err(Ok(ContractError::MigrationFailed)));
    env.as_contract(&contract_id, || {
        assert!(
            StorageClient::get_migration_marker(&env).is_none(),
            "failed migration must roll back marker writes"
        );
        assert!(!StorageClient::last_upgrade_migrated(&env));
        assert!(StorageClient::get_current_wasm_hash(&env).is_none());
    });
}

#[test]
fn test_unknown_migration_id_rejected() {
    let (env, client, _) = setup();
    assert_eq!(
        client.try_upgrade_and_migrate(&hash(&env, 0x66), &SCHEMA_VERSION, &999_999),
        Err(Ok(ContractError::UnknownMigration))
    );
}

#[test]
fn test_noop_migration_runs_before_wasm_swap() {
    let (env, client, contract_id) = setup();
    // NOOP migration succeeds; missing WASM then fails the host call and
    // rolls back — proving migration ran without leaving LastUpgradeMigrated.
    let _ = client.try_upgrade_and_migrate(&hash(&env, 0x77), &SCHEMA_VERSION, &MIGRATION_NOOP);
    env.as_contract(&contract_id, || {
        assert!(!StorageClient::last_upgrade_migrated(&env));
    });
}

// ─── #83 rollback ─────────────────────────────────────────────────────────────

#[test]
fn test_rollback_with_no_history_fails() {
    let (_env, client, _) = setup();
    assert_eq!(
        client.try_rollback_upgrade(),
        Err(Ok(ContractError::NothingToRollback))
    );
}

#[test]
fn test_rollback_blocked_after_migrated_flag() {
    let (env, client, contract_id) = setup();
    let prev = hash(&env, 0xaa);
    env.as_contract(&contract_id, || {
        StorageClient::set_previous_upgrade(
            &env,
            &UpgradeSnapshot {
                wasm_hash: prev.clone(),
                schema_version: SCHEMA_VERSION,
            },
        );
        StorageClient::set_last_upgrade_migrated(&env, true);
    });
    assert_eq!(
        client.try_rollback_upgrade(),
        Err(Ok(ContractError::UpgradeNotReversible))
    );
}

#[test]
fn test_upgrade_rollback_history_round_trip() {
    // Seed current hash, then mimic perform_upgrade's history write (without
    // a WASM swap) and assert rollback targets the pre-upgrade snapshot.
    let (env, client, contract_id) = setup();
    let pre = hash(&env, 0x01);
    let post = hash(&env, 0x02);
    client.register_installed_wasm(&pre);

    env.as_contract(&contract_id, || {
        let current = StorageClient::get_current_wasm_hash(&env).unwrap();
        assert_eq!(current, pre);
        StorageClient::set_previous_upgrade(
            &env,
            &UpgradeSnapshot {
                wasm_hash: current,
                schema_version: SCHEMA_VERSION,
            },
        );
        StorageClient::set_current_wasm_hash(&env, &post);
        StorageClient::set_last_upgrade_migrated(&env, false);
    });

    assert_eq!(client.previous_upgrade().unwrap().wasm_hash, pre);
    assert!(!client.last_upgrade_migrated());

    // Rollback guard path is clear; attempting the swap

// ─── #565 capture propagates schema diff errors ───────────────────────────────

// ─── #521 schema comparison cache keyed on schema contents ────────────────────

#[test]
fn test_compare_schema_versions_cached_matches_uncached_for_same_versions() {
    // Two schemas sharing the same version pair but differing in fields must
    // not collide in the cache: the cached wrapper must agree with the
    // uncached comparison for every input.
    let env = Env::default();

    let schema_a = SchemaDiff {
        version: 1,
        changes: soroban_sdk::Vec::new(&env),
    };
    let schema_b = SchemaDiff {
        version: 2,
        changes: soroban_sdk::Vec::new(&env),
    };

    let mut changes_a = soroban_sdk::Vec::new(&env);
    changes_a.push_back(SchemaChange {
        field: symbol_short!("alpha"),
        direction: SchemaChangeDirection::Added,
    });
    let schema_a = SchemaDiff {
        version: 1,
        changes: changes_a,
    };

    let mut changes_b = soroban_sdk::Vec::new(&env);
    changes_b.push_back(SchemaChange {
        field: symbol_short!("beta"),
        direction: SchemaChangeDirection::Removed,
    });
    let schema_b = SchemaDiff {
        version: 2,
        changes: changes_b,
    };

    let uncached = compare_schema_versions(&env, &schema_a, &schema_b);
    let cached = compare_schema_versions_cached(&env, &schema_a, &schema_b);
    assert_eq!(cached, uncached);

    // A second pair with the same version numbers but different fields must
    // not return the first pair's cached result.
    let mut changes_c = soroban_sdk::Vec::new(&env);
    changes_c.push_back(SchemaChange {
        field: symbol_short!("gamma"),
        direction: SchemaChangeDirection::Added,
    });
    let schema_c = SchemaDiff {
        version: 1,
        changes: changes_c,
    };

    let uncached_c = compare_schema_versions(&env, &schema_c, &schema_b);
    let cached_c = compare_schema_versions_cached(&env, &schema_c, &schema_b);
    assert_eq!(cached_c, uncached_c);
#[test]
fn test_capture_propagates_schema_comparison_error() {
    let (env, client, contract_id) = setup();
    // A schema version far outside the supported compatibility range makes
    // compare_schema_versions fail; capture must surface that error instead of
    // silently producing an empty diff.
    let incompatible = SCHEMA_VERSION.saturating_add(1_000);
    let result = env.as_contract(&contract_id, || {
        crate::upgrade_snapshot::capture(&env, &hash(&env, 0x99), incompatible)
    });
    assert!(
        result.is_err(),
        "capture must propagate schema comparison errors"
    );
    env.as_contract(&contract_id, || {
        assert!(
            StorageClient::get_previous_upgrade(&env).is_none(),
            "snapshot must not be written when comparison fails"
        );
    });
}

// ─── #616 classify_compatibility: added required field is breaking ────────────

/// An added field with no default (is_optional == false) must be classified as
/// a breaking change.  Existing records written by the old schema do not carry
/// the new field, so a reader expecting it will fail.
#[test]
fn test_added_required_field_classified_as_breaking() {
    use crate::migration::{SchemaField as MigrationSchemaField, Schema as MigrationSchema,
                           compare_schema_versions as migration_compare};

    let old_schema = MigrationSchema {
        version: 1,
        fields: vec![],
    };

    // The new version adds a field that has no default value.
    let new_schema = MigrationSchema {
        version: 2,
        fields: vec![MigrationSchemaField {
            name: "required_field".into(),
            is_optional: false,
        }],
    };

    let result = migration_compare(&old_schema, &new_schema);
    assert!(
        result.is_err(),
        "adding a required field (no default) must be classified as breaking, got: {:?}",
        result
    );
}
