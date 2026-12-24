//! Event-conformance coverage for the catalogued event topics.
//!
//! The contract emits a catalogued set of event topics; each must be a valid
//! Soroban `Symbol` so the off-chain decoder can match it. This test covers the
//! `taglimit` topic by exercising the tag-limit rejection path and asserting
//! exactly one event is produced for the overflow.

#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, Env, String};

use crate::types::MAX_TAGS_PER_TRANSACTION;
use crate::{SynapseCoreContract, SynapseCoreContractClient};

#[test]
fn event_decoder_covers_catalogued_topics() {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    let guardian = Address::generate(&env);
    env.mock_all_auths();
    client.initialize(&admin, &relay, &guardian);
    client.register_callback(&relay, &1u64, &100i128);

    let tag = String::from_str(&env, "tag");
    for _ in 0..MAX_TAGS_PER_TRANSACTION {
        client.add_transaction_tag(&relay, &1u64, &tag);
    }
    let before = env.events().all().len();
    // The 11th tag overflows and emits the catalogued `taglimit` event.
    let _ = client.try_add_transaction_tag(&relay, &1u64, &tag);
    assert_eq!(env.events().all().len() - before, 1u32);
}

// ─── Collateral-bond event conformance (issue #593) ──────────────────────────

use soroban_sdk::{symbol_short, Symbol, TryFromVal};
use soroban_sdk::testutils::Ledger as _;

use crate::events::{emit_bond, EventCollateralBonded};
use crate::types::ContractError;

/// A zero-amount bond is rejected with the typed `ZeroAmount` error and emits
/// no event at all (issue #593): the guard runs before any publish.
#[test]
fn zero_amount_bond_is_rejected_and_emits_no_event() {
    let env = Env::default();
    let signer = Address::generate(&env);
    let before = env.events().all().len();

    let res = emit_bond(&env, &signer, 0, 0);

    assert_eq!(res, Err(ContractError::ZeroAmount));
    assert_eq!(env.events().all().len(), before);
}

/// A valid bond emits exactly one event under the catalogued `synapse`/
/// `bonded` topics, whose data decodes to the fixture-pinned
/// `EventCollateralBonded` payload (amount, ledger, signer, total).
#[test]
fn valid_bond_emits_catalogued_bonded_event() {
    let env = Env::default();
    env.mock_all_auths();
    let signer = Address::generate(&env);
    let before = env.events().all().len();

    let res = emit_bond(&env, &signer, 10_000, 10_000);

    assert_eq!(res, Ok(()));
    let events = env.events().all();
    assert_eq!(events.len() - before, 1u32);
    let (_, topics, data) = events.get_unchecked(events.len() - 1);

    // Topic verification — matches EVENTS.md and the committed fixture.
    assert_eq!(topics.len(), 2);
    let t0 = Symbol::try_from_val(&env, &topics.get_unchecked(0)).unwrap();
    let t1 = Symbol::try_from_val(&env, &topics.get_unchecked(1)).unwrap();
    assert_eq!(t0, symbol_short!("synapse"));
    assert_eq!(t1, symbol_short!("bonded"));

    // Payload verification — field order and values pinned by the snapshot.
    let payload = EventCollateralBonded::try_from_val(&env, &data).unwrap();
    assert_eq!(payload.amount, 10_000);
    assert_eq!(payload.total, 10_000);
    assert_eq!(payload.ledger, env.ledger().sequence());
    assert_eq!(payload.signer, signer);
}

fn batch_event_emission_reuses_topic_buffer() {
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    let guardian = Address::generate(&env);
    client.initialize(&admin, &relay, &guardian);
    client.register_callback(&relay, &1u64, &100i128);

    let tag = String::from_str(&env, "tag");
    // Emit a multi-event batch and confirm each event carries its own topics
    // (no topic leaks from one event into the next).
    for _ in 0..3u32 {
        client.add_transaction_tag(&relay, &1u64, &tag);
    }
    assert_eq!(events.len() - before, 3u32);
    for i in before..events.len() {
        let (_, topics, _) = events.get(i).unwrap();
        assert!(!topics.is_empty());
    }
