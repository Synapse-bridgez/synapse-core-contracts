//! Soroban smart contract crate.
//!
//! This crate exposes the contract entry points and supporting modules.

#![no_std]

mod admin;
mod events;
mod migration;
mod storage;
mod types;
mod validation;

use soroban_sdk::{contract, contractimpl, Address, Env, String};

use crate::types::{CallbackPayload, ContractError, Transaction, TransactionStatus};

// ─── Public contract interface ───────────────────────────────────────────────

#[contract]
pub struct SynapseCoreContract;

#[contractimpl]
#[allow(clippy::needless_pass_by_value)]
impl SynapseCoreContract {
    // ── Initialisation ────────────────────────────────────────────────────────

    /// Initialise the contract; can only be called once.
    ///
    /// # Errors
    /// - [`ContractError::AlreadyInitialised`] if called a second time.
    pub fn initialize(
        env: Env,
        admin: Address,
        relay_signer: Address,
    ) -> Result<(), ContractError> {
        if storage::is_initialised(&env) {
            return Err(ContractError::AlreadyInitialised);
        }
        storage::set_admin(&env, admin.clone());
        storage::set_relay_signer(&env, relay_signer.clone());
        storage::set_paused(&env, false);
        storage::set_initialised(&env);
        Ok(())
    }

    /// Register a new anchor callback.
    ///
    /// # Errors
    /// - [`ContractError::ContractPaused`] while the emergency pause is engaged.
    /// - [`ContractError::NotInitialised`] before `initialize`.
    /// - [`ContractError::ZeroAmount`] for a zero or negative amount.
    pub fn register_callback(env: Env, payload: CallbackPayload) -> Result<String, ContractError> {
        if !storage::is_initialised(&env) {
            return Err(ContractError::NotInitialised);
        }
        if storage::is_paused(&env) {
            return Err(ContractError::ContractPaused);
        }

        let relay = storage::get_relay_signer(&env).ok_or(ContractError::NotInitialised)?;
        relay.require_auth();

        validation::validate_nonzero_amount(payload.amount)?;

        let counter_key = types::DataKey::Transaction(0);
        let tx_id: u64 = env.storage().instance().get(&counter_key).unwrap_or(0_u64) + 1;
        env.storage().instance().set(&counter_key, &tx_id);

        let tx = Transaction {
            id: tx_id,
            status: TransactionStatus::Pending,
            amount: payload.amount,
            stellar_tx_hash: String::from_str(&env, ""),
            anchor_transaction_id: payload.anchor_transaction_id.clone(),
        };
        storage::save_transaction(&env, tx);

        Ok(payload.transaction_id)
    }

    /// Mark a `Pending` transaction as `Processing`.
    ///
    /// # Errors
    /// - [`ContractError::NotFound`] for an unknown `tx_id`.
    pub fn start_processing(env: Env, tx_id: u64, caller: Address) -> Result<(), ContractError> {
        let admin = storage::get_admin(&env).ok_or(ContractError::NotInitialised)?;
        let relay = storage::get_relay_signer(&env).ok_or(ContractError::NotInitialised)?;
        admin::require_relay_or_admin(&caller, &admin, &relay)?;

        let mut tx = storage::get_transaction(&env, tx_id).ok_or(ContractError::NotFound)?;
        if tx.status != TransactionStatus::Pending {
            return Err(ContractError::InvalidTagCharacter);
        }
        tx.status = TransactionStatus::Processing;
        storage::save_transaction(&env, tx);
        Ok(())
    }

    /// Read-only query returning the current admin, if set.
    pub fn admin(env: Env) -> Option<Address> {
        storage::get_admin(&env)
    }

    /// Whether the contract is paused.
    pub fn is_paused(env: Env) -> bool {
        storage::is_paused(&env)
    }

    /// Pause the contract (admin only).
    pub fn pause(env: Env, caller: Address) -> Result<(), ContractError> {
        let admin = storage::get_admin(&env).ok_or(ContractError::NotInitialised)?;
        admin::require_admin(&env, &caller, &admin)?;
        storage::set_paused(&env, true);
        Ok(())
    }

    /// Unpause the contract (admin only).
    pub fn unpause(env: Env, caller: Address) -> Result<(), ContractError> {
        let admin = storage::get_admin(&env).ok_or(ContractError::NotInitialised)?;
        admin::require_admin(&env, &caller, &admin)?;
        storage::set_paused(&env, false);
        Ok(())
    }
}
