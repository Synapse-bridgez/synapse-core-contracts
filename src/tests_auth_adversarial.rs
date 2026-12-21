//! Adversarial authorization tests for privileged configuration paths.
//!
//! Issue #624 adds the guard under test here: configuring a relay-signer
//! approval threshold must fail with a typed error when the *effective*
//! signer set — including the one-of-one legacy fallback described in
//! ADR-0004 — is empty. A threshold is a quorum over a set; with no members
//! the configuration is unusable, so the contract refuses it instead of
//! storing a quorum no call can ever satisfy (or, worse, silently treating
//! every gated relay call as authorized because zero approvals trivially
//! reach a zero threshold).
//!
//! The companion cases below pin the rest of the threshold setter's contract:
//! the legacy one-signer contract *does* accept a threshold of one, an
//! out-of-range quorum is rejected as invalid input, and the setter stays
//! admin-gated. The quorum/approval counting itself and `add_relay_signer`
//! are deliberately untouched; their behaviour is asserted in
//! `src/test_recovery.rs` and in `src/storage.rs`'s unit tests.

#![cfg(test)]

use soroban_sdk::{testutils::Address as _, Address, BytesN, Env};

use crate::storage::StorageClient;
use crate::types::{ContractError, StorageKey};
use crate::{SynapseCoreContract, SynapseCoreContractClient};

fn setup() -> (Env, SynapseCoreContractClient<'static>, Address, Address) {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    env.mock_all_auths();
    client.initialize(&admin, &relay);
    (env, client, admin, relay)
}

/// Issue #624: a threshold configured while the effective signer set is empty
/// must be rejected with the typed `SignerSetEmpty` error.
///
/// The scenario removes every form of signer storage (the legacy single
/// signer written by `initialize`, with no explicit N-of-M set materialized),
/// so [`StorageClient::relay_signer_set`] — the accessor that applies the
/// one-of-one fallback — observes a genuinely empty set.
#[test]
fn test_set_relay_threshold_rejects_empty_signer_set() {
    let (env, client, _admin, _relay) = setup();

    // Sanity: the initialized contract presents a one-of-one set, so the
    // legacy fallback path itself is not what this test exercises.
    assert_eq!(StorageClient::relay_signer_set(&env).signers.len(), 1);

    env.as_contract(&client.address, || {
        env.storage()
            .persistent()
            .remove(&StorageKey::RelaySigner);
    });
    assert_eq!(StorageClient::relay_signer_set(&env).signers.len(), 0);

    // Both the entry point and the storage-level setter must fail closed
    // with the same typed error; nothing may be persisted by the attempt.
    assert_eq!(
        client.try_set_relay_threshold(&1),
        Err(Ok(ContractError::SignerSetEmpty))
    );
    assert_eq!(
        StorageClient::set_relay_threshold(&env, 1),
        Err(ContractError::SignerSetEmpty)
    );
    assert_eq!(
        StorageClient::relay_threshold(&env),
        0,
        "an empty set has no quorum, so the effective threshold must read zero"
    );
}

/// The legacy single-signer contract accepts a one-of-one threshold: the
/// fallback set is a real set, not an empty one.
#[test]
fn test_set_relay_threshold_accepts_one_of_one_legacy_set() {
    let (_env, client, _admin, _relay) = setup();
    assert_eq!(client.try_set_relay_threshold(&1), Ok(Ok(())));
    assert_eq!(client.relay_threshold(), 1);
}

/// An out-of-range quorum is invalid input, never silently clamped.
#[test]
fn test_set_relay_threshold_rejects_out_of_range_quorum() {
    let (env, client, _admin, _relay) = setup();
    let second = Address::generate(&env);
    client.add_relay_signer(&second);

    assert_eq!(
        client.try_set_relay_threshold(&0),
        Err(Ok(ContractError::InvalidThreshold))
    );
    assert_eq!(
        client.try_set_relay_threshold(&3),
        Err(Ok(ContractError::InvalidThreshold))
    );
    assert_eq!(client.try_set_relay_threshold(&2), Ok(Ok(())));
    assert_eq!(client.relay_threshold(), 2);
    assert_eq!(client.relay_signer_set().threshold, 2);
}

/// The threshold setter stays admin-gated: with auth mocking disabled the
/// invocation is rejected outright, so no unauthenticated caller can rewrite
/// the quorum. (A typed `Unauthorized` is reserved for authenticated callers
/// that fail the role check; Soroban reports an unauthenticated invoke as a
/// host error, which `try_` surfaces as an `Err`.)
#[test]
fn test_set_relay_threshold_requires_admin_auth() {
    let (env, client, _admin, _relay) = setup();
    env.set_auths(&[]);
    assert!(client.try_set_relay_threshold(&1).is_err());
}

/// Seeding helper sanity used by the rollback-history tests elsewhere:
/// registering an installed WASM hash gives upgrade bookkeeping a non-empty
/// starting point.
#[test]
fn test_upgrade_bookkeeping_seed_round_trip() {
    let (env, client, _admin, _relay) = setup();
    let hash = BytesN::from_array(&env, &[0x5au8; 32]);
    client.register_installed_wasm(&hash);
    env.as_contract(&client.address, || {
        assert_eq!(StorageClient::get_current_wasm_hash(&env), Some(hash));
    });
}
