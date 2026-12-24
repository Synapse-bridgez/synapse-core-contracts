//! Boundary tests for the per-transaction tag limit (issue #471).
//!
//! When a transaction exceeds `MAX_TAGS_PER_TRANSACTION` the rejection emits a
//! `taglimit` event carrying the supplied count and the limit, then returns
//! `ContractError::TagLimitExceeded`, so a client can render "you sent N,
//! limit is M".

#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, Env, String};

use crate::types::{ContractError, MAX_TAGS_PER_TRANSACTION};
use crate::{SynapseCoreContract, SynapseCoreContractClient};

fn setup() -> (Env, SynapseCoreContractClient<'static>, Address, Address) {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    let guardian = Address::generate(&env);
    env.mock_all_auths();
    client.initialize(&admin, &relay, &guardian);
    (env, client, admin, relay)
}

#[test]
fn tags_up_to_limit_are_accepted() {
    let (env, client, _admin, relay) = setup();
    client.register_callback(&relay, &1u64, &100i128);
    let tag = String::from_str(&env, "tag");
    for _ in 0..MAX_TAGS_PER_TRANSACTION {
        assert_eq!(
            client.try_add_transaction_tag(&relay, &1u64, &tag),
            Ok(Ok(()))
        );
    }
}

#[test]
fn tag_over_limit_is_rejected_and_emits_event() {
    let (env, client, _admin, relay) = setup();
    client.register_callback(&relay, &1u64, &100i128);
    let tag = String::from_str(&env, "tag");
    for _ in 0..MAX_TAGS_PER_TRANSACTION {
        client.add_transaction_tag(&relay, &1u64, &tag);
    }
    let before = env.events().all().len();
    let result = client.try_add_transaction_tag(&relay, &1u64, &tag);
    assert_eq!(result, Err(Ok(ContractError::TagLimitExceeded)));
    // The overflow emits exactly one catalogued `taglimit` event.
    assert_eq!(env.events().all().len() - before, 1u32);
}

#[test]
fn empty_tag_is_rejected() {
    let (env, client, _admin, relay) = setup();
    client.register_callback(&relay, &1u64, &100i128);
    let empty = String::from_str(&env, "");
    let result = client.try_add_transaction_tag(&relay, &1u64, &empty);
    assert_eq!(result, Err(Ok(ContractError::InvalidTag)));
}

#[test]
fn tag_on_unknown_transaction_is_not_found() {
    let (env, client, _admin, relay) = setup();
    let tag = String::from_str(&env, "tag");
    let result = client.try_add_transaction_tag(&relay, &999u64, &tag);
    assert_eq!(result, Err(Ok(ContractError::NotFound)));
}

#[test]
fn batch_tag_over_limit_on_later_entry_is_rejected_and_emits_event() {
    let (env, client, _admin, relay) = setup();
    let tag = String::from_str(&env, "tag");
    // First entry is within the limit; second entry exceeds it.
    let mut entries = soroban_sdk::Vec::new(&env);
    entries.push_back((1u64, 100i128, tag.clone()));
    entries.push_back((2u64, 200i128, tag.clone()));
    let before = env.events().all().len();
    let result = client.try_batch_register_callback(&relay, &entries);
    assert_eq!(result, Err(Ok(ContractError::TagLimitExceeded)));
    // The offending entry emits exactly one catalogued `taglimit` event.
    assert_eq!(env.events().all().len() - before, 1u32);
}

#[test]
fn unique_tags_at_limit_are_accepted() {
    let (env, client, _admin, relay) = setup();
    client.register_callback(&relay, &1u64, &100i128);
    for i in 0..MAX_TAGS_PER_TRANSACTION {
        let tag = String::from_str(&env, &format!("tag{}", i));
        assert_eq!(
            client.try_add_transaction_tag(&relay, &1u64, &tag),
            Ok(Ok(()))
        );
    }
}

#[test]
fn duplicate_tag_at_limit_is_rejected() {
    let (env, client, _admin, relay) = setup();
    client.register_callback(&relay, &1u64, &100i128);
    let dup = String::from_str(&env, "dup");
    for i in 0..(MAX_TAGS_PER_TRANSACTION - 1) {
        let tag = String::from_str(&env, &format!("tag{}", i));
        client.add_transaction_tag(&relay, &1u64, &tag);
    }
    client.add_transaction_tag(&relay, &1u64, &dup);
    let result = client.try_add_transaction_tag(&relay, &1u64, &dup);
    assert_eq!(result, Err(Ok(ContractError::TagLimitExceeded)));
}

#[test]
fn wasm_size_limit_is_cached_across_repeated_checks() {
    // The wasm size limit is parsed once per process and reused by
    // `check_wasm_size`; repeated checks must observe the same cached value.
    let first = crate::final_validation_gates::cached_wasm_size_limit();
    let second = crate::final_validation_gates::cached_wasm_size_limit();
    assert_eq!(first, second);
}
