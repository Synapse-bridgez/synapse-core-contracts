//! Event emission helpers.
//!
//! `emit_bond` publishes the catalogued `synapse`/`bonded` collateral-bond
//! event (issue #593) and rejects a zero amount with a typed error before any
//! publish. `emit_tag_limit_exceeded` reports the supplied tag count and the
//! limit when a transaction exceeds `MAX_TAGS_PER_TRANSACTION` (issue #471).
//! Soroban errors are codes, not structured data, so the counts travel in the
//! event and the error carries only the stable code — letting a client render
//! "you sent N, limit is M".

use soroban_sdk::{contracttype, symbol_short, Address, Env, Symbol, Vec};

/// Payload of the `synapse`/`bonded` collateral-bond event (issue #593).
///
/// Field declaration order is part of the wire schema and mirrors the
/// committed fixture `fixtures/event_snapshots/bond_collateral_initial.snap`
/// (`amount`, `ledger`, `signer`, `total`); reordering fields would change the
/// encoded event data and break subscribers.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventCollateralBonded {
    /// Amount bonded by this call, in stroops.
    pub amount: i128,
    /// Ledger sequence at which the bond was recorded.
    pub ledger: u32,
    /// Address of the bonding relay signer.
    pub signer: Address,
    /// Signer's total bonded collateral after this call, in stroops.
    pub total: i128,
}

/// Emit the catalogued `synapse`/`bonded` collateral-bond event.
///
/// Publishes one event whose data is an [`EventCollateralBonded`] payload with
/// `ledger` taken from the current ledger sequence.
///
/// # Errors
/// - [`crate::types::ContractError::ZeroAmount`] when `amount` is zero; the
///   rejection happens before any publish so a rejected bond emits no event
///   (issue #593).
pub fn emit_bond(
    env: &Env,
    signer: &Address,
    amount: i128,
    total: i128,
) -> Result<(), crate::types::ContractError> {
    if amount == 0 {
        return Err(crate::types::ContractError::ZeroAmount);
    }
    let mut topics: Vec<Symbol> = Vec::new(env);
    topics.push_back(symbol_short!("synapse"));
    topics.push_back(symbol_short!("bonded"));
    let data = EventCollateralBonded {
        amount,
        ledger: env.ledger().sequence(),
        signer: signer.clone(),
        total,
    };
    env.events().publish(topics, data);
    Ok(())
}

/// Emit the `taglimit` event carrying the supplied count and the limit.
pub fn emit_tag_limit_exceeded(env: &Env, supplied: u32, limit: u32) {
    let mut topics: Vec<Symbol> = Vec::new(env);
    topics.push_back(symbol_short!("taglimit"));
    let mut data: Vec<u32> = Vec::new(env);
    data.push_back(supplied);
    data.push_back(limit);
    env.events().publish(topics, data);
}
