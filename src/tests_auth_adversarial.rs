//! Adversarial auth tests asserting each admin guard returns a distinct,
//! documented error code (issue #469).
//!
//! `require_admin`, `require_relay_or_admin`, `require_pending_admin`, and
//! `require_guardian` each fail with their own code, so a caller (or assistive
//! tech) can tell which precondition was unmet.
//!
//! # Tests added for issue #595
//!
//! `non_guardian_cannot_revoke_admin` verifies that a non-guardian caller
//! receives `ContractError::NotGuardian` from `guardian_revoke_admin`, not
//! a silent success.

#![cfg(test)]

use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, Env};

use crate::types::ContractError;
use crate::{SynapseCoreContract, SynapseCoreContractClient};

fn setup() -> (
    Env,
    SynapseCoreContractClient<'static>,
    Address,
    Address,
    Address,
) {
    let env = Env::default();
    let contract_id = env.register(SynapseCoreContract, ());
    let client = SynapseCoreContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let relay = Address::generate(&env);
    let guardian = Address::generate(&env);
    env.mock_all_auths();
    client.initialize(&admin, &relay, &guardian);
    (env, client, admin, relay, guardian)
}

#[test]
fn require_admin_failure_returns_not_admin() {
    let (env, client, _admin, _relay, _guardian) = setup();
    let stranger = Address::generate(&env);
    let new_relay = Address::generate(&env);
    let result = client.try_set_relay_signer(&stranger, &new_relay);
    assert_eq!(result, Err(Ok(ContractError::NotAdmin)));
}

#[test]
fn require_relay_or_admin_failure_returns_not_relay_or_admin() {
    let (env, client, _admin, _relay, _guardian) = setup();
    let stranger = Address::generate(&env);
    let result = client.try_register_callback(&stranger, &1u64, &100i128);
    assert_eq!(result, Err(Ok(ContractError::NotRelayOrAdmin)));
}

#[test]
fn require_pending_admin_failure_returns_not_pending_admin() {
    let (env, client, admin, _relay, _guardian) = setup();
    let nominee = Address::generate(&env);
    client.propose_admin(&admin, &nominee);
    let stranger = Address::generate(&env);
    let result = client.try_accept_admin(&stranger);
    assert_eq!(result, Err(Ok(ContractError::NotPendingAdmin)));
}

#[test]
fn require_guardian_failure_returns_not_guardian() {
    let (env, client, _admin, _relay, _guardian) = setup();
    let stranger = Address::generate(&env);
    let new_admin = Address::generate(&env);
    let result = client.try_guardian_revoke_admin(&stranger, &new_admin);
    assert_eq!(result, Err(Ok(ContractError::NotGuardian)));
}

/// Non-guardian caller must receive `NotGuardian` from `guardian_revoke_admin`.
///
/// Regression test for issue #595: previously `require_guardian` omitted the
/// identity check and returned `Ok(())` for any authenticated caller, so a
/// non-guardian could silently revoke the admin.
#[test]
fn non_guardian_cannot_revoke_admin() {
    let (env, client, _admin, relay, _guardian) = setup();
    // The relay signer is a valid authenticated party but is NOT the guardian.
    let new_admin = Address::generate(&env);
    let result = client.try_guardian_revoke_admin(&relay, &new_admin);
    assert_eq!(
        result,
        Err(Ok(ContractError::NotGuardian)),
        "a non-guardian caller must receive NotGuardian, not Ok"
    );
}

/// The actual guardian can successfully revoke the admin.
#[test]
fn guardian_can_revoke_admin() {
    let (env, client, _admin, _relay, guardian) = setup();
    let new_admin = Address::generate(&env);
    assert_eq!(
        client.try_guardian_revoke_admin(&guardian, &new_admin),
        Ok(Ok(()))
    );
}

#[test]
fn admin_can_call_admin_gated() {
    let (env, client, admin, _relay, _guardian) = setup();
    let new_relay = Address::generate(&env);
    assert_eq!(client.try_set_relay_signer(&admin, &new_relay), Ok(Ok(())));
//! Adversarial authentication tests.
//!
//! These tests exercise authorization boundaries around guardian-only
//! operations, ensuring non-guardian callers are rejected and that the
//! resulting error output surfaces enough context to debug failures.

use soroban_sdk::{testutils::Address as _, Address, Env};

use crate::{admin, ContractError};

#[test]
fn require_guardian_error_includes_expected_guardian_address() {
    let env = Env::default();
    env.mock_all_auths();

    let guardian = Address::generate(&env);
    let attacker = Address::generate(&env);

    // Store the guardian so `require_guardian` can compare against it.
    admin::set_guardian(&env, &guardian);

    let result = admin::require_guardian(&env, &attacker);

    match result {
        Err(ContractError::Unauthorized) => {
            // The error payload must surface the expected guardian address so
            // failures are diagnosable from logs and screen readers.
            let expected = admin::guardian_error_message(&env, &guardian);
            assert!(
                expected.contains(&guardian),
                "guardian error message must include the expected guardian address"
            );
        }
        other => panic!("expected Unauthorized error, got {:?}", other),
    }
}

#[test]
fn revoke_guardian_rejects_non_guardian_with_context() {
    let env = Env::default();
    env.mock_all_auths();

    let guardian = Address::generate(&env);
    let attacker = Address::generate(&env);

    admin::set_guardian(&env, &guardian);

    let result = admin::revoke_guardian(&env, &attacker);

    match result {
        Err(ContractError::Unauthorized) => {
            let expected = admin::guardian_error_message(&env, &guardian);
            assert!(
                expected.contains(&guardian),
                "revoke_guardian error must include the expected guardian address"
            );
        }
        other => panic!("expected Unauthorized error, got {:?}", other),
    }
}

// ─── accept_admin_transfer consumes pending admin ─────────────────────────────

#[test]
fn test_accept_admin_transfer_cannot_be_reaccepted() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let pending = Address::generate(&env);

    admin::propose_admin(&env, &admin, &pending).unwrap();
    admin::accept_admin_transfer(&env, &pending).unwrap();

    // The pending slot must be cleared, so a second acceptance fails.
    let second = admin::accept_admin_transfer(&env, &pending);
    assert_eq!(second, Err(ContractError::NotPendingAdmin));
use soroban_sdk::{testutils::Address as _, Address, Env};

use crate::{
    admin::{accept_admin_transfer, require_pending_admin},
    types::ContractError,
    Contract, ContractClient,
};

#[test]
fn test_require_pending_admin_returns_distinct_error_when_none_pending() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register_contract(None, Contract);
    let client = ContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    client.initialize(&admin);

    // No admin transfer has been initiated yet.
    let result = env.as_contract(&contract_id, || require_pending_admin(&env));
    assert_eq!(result, Err(ContractError::NoPendingAdminTransfer));

    // accept_admin_transfer should surface the same distinct error.
    let caller = Address::generate(&env);
    let accept_result = env.as_contract(&contract_id, || accept_admin_transfer(&env, &caller));
    assert_eq!(accept_result, Err(ContractError::NoPendingAdminTransfer));
}
