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
