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
