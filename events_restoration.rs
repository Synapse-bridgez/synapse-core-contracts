// src/events.rs - Issues #250, #252, #251, #249, #593
// Event restoration for upgrade lifecycle, bonding/slashing, relay, and self-check
// Issue #593: `emit_bond` now rejects a zero amount with a typed error instead
// of silently returning without publishing.

#![no_std]

use soroban_sdk::{contracterror, Address, Env, Symbol, symbol_short};

/// Typed errors returned by the event emitters in this module.
///
/// Mirrors the crate-level `ContractError` codes so the standalone
/// restoration module can reject invalid emissions the same way the
/// contract's entry points reject invalid calls.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    /// A supplied amount was zero. Bonding with a zero amount is rejected
    /// with this error before any event is published, so subscribers never
    /// observe a no-op bond (issue #593).
    ZeroAmount = 1,
}

// ============================================================================
// Issue #250: Upgrade-Lifecycle Events
// ============================================================================

pub fn emit_upgrade_proposed(env: &Env, proposer: &Address, wasm_hash: &[u8; 32]) {
    env.events().publish(
        (symbol_short!("upgrade"), symbol_short!("propose")),
        (proposer, wasm_hash),
    );
}

pub fn emit_upgrade_finalized(env: &Env, executor: &Address, wasm_hash: &[u8; 32]) {
    env.events().publish(
        (symbol_short!("upgrade"), symbol_short!("finalize")),
        (executor, wasm_hash),
    );
}

pub fn emit_upgrade_cancelled(env: &Env, canceller: &Address) {
    env.events().publish(
        (symbol_short!("upgrade"), symbol_short!("cancel")),
        canceller,
    );
}

pub fn emit_upgrade_rollback(env: &Env, executor: &Address) {
    env.events().publish(
        (symbol_short!("upgrade"), symbol_short!("rollback")),
        executor,
    );
}

// ============================================================================
// Issue #252: Collateral Bonding/Slashing Events
// ============================================================================

/// Emit the `bond` event for a collateral deposit.
///
/// A zero `amount` is rejected with [`ContractError::ZeroAmount`] *before*
/// any publish, so callers cannot silently skip emission (issue #593);
/// non-zero amounts publish exactly as before.
pub fn emit_bond(
    env: &Env,
    bonder: &Address,
    amount: i128,
    collateral_id: u32,
) -> Result<(), ContractError> {
    if amount == 0 {
        return Err(ContractError::ZeroAmount);
    }
    env.events().publish(
        (symbol_short!("bond"),),
        (bonder, amount, collateral_id),
    );
    Ok(())
}

pub fn emit_unbond_requested(env: &Env, unbonder: &Address, amount: i128, collateral_id: u32) {
    env.events().publish(
        (symbol_short!("unbond-req"),),
        (unbonder, amount, collateral_id),
    );
}

pub fn emit_unbond_claimed(env: &Env, claimer: &Address, amount: i128, collateral_id: u32) {
    env.events().publish(
        (symbol_short!("unbond-claim"),),
        (claimer, amount, collateral_id),
    );
}

pub fn emit_slash(env: &Env, slashed: &Address, amount: i128, reason: &Symbol) {
    env.events().publish(
        (symbol_short!("slash"),),
        (slashed, amount, reason),
    );
}

// ============================================================================
// Issue #251: Relay-Signer-Set Change Events
// ============================================================================

pub fn emit_relay_signer_rotated(env: &Env, old_signer: &Address, new_signer: &Address) {
    env.events().publish(
        (symbol_short!("relay"),),
        (symbol_short!("rotate"), old_signer, new_signer),
    );
}

pub fn emit_relay_signer_added(env: &Env, signer: &Address, threshold: u32) {
    env.events().publish(
        (symbol_short!("relay"),),
        (symbol_short!("add"), signer, threshold),
    );
}

pub fn emit_relay_signer_removed(env: &Env, signer: &Address, threshold: u32) {
    env.events().publish(
        (symbol_short!("relay"),),
        (symbol_short!("remove"), signer, threshold),
    );
}

pub fn emit_relay_threshold_changed(env: &Env, old_threshold: u32, new_threshold: u32) {
    env.events().publish(
        (symbol_short!("relay"),),
        (symbol_short!("threshold"), old_threshold, new_threshold),
    );
}

// ============================================================================
// Issue #249: Upgrade Self-Check Events
// ============================================================================

pub fn emit_self_check_passed(env: &Env, check_id: &Symbol, details: &Symbol) {
    env.events().publish(
        (symbol_short!("self-check"), symbol_short!("passed")),
        (check_id, details),
    );
}

pub fn emit_self_check_failed(env: &Env, check_id: &Symbol, reason: &Symbol) {
    env.events().publish(
        (symbol_short!("self-check"), symbol_short!("failed")),
        (check_id, reason),
    );
}

// ============================================================================
// Helper: Emit all events from post-upgrade self-check
// ============================================================================

pub fn emit_post_upgrade_check_events(env: &Env, success: bool) {
    if success {
        emit_self_check_passed(
            env,
            &symbol_short!("storage"),
            &symbol_short!("ok"),
        );
        emit_self_check_passed(
            env,
            &symbol_short!("signers"),
            &symbol_short!("ok"),
        );
    } else {
        emit_self_check_failed(
            env,
            &symbol_short!("storage"),
            &symbol_short!("corrupt"),
        );
    }
}
