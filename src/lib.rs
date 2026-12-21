//! Synapse Core contract: on-chain transaction registry and phase router.
//!
//! The crate is built as a `cdylib` WASM module. Entry points live in the
//! `#[contractimpl]` block below and are grouped by feature: bootstrap and
//! roles, transaction lifecycle, admin transfers, relay-signer set
//! (ADR-0004), param registry and economics (Wave 2), treasury withdrawals
//! (ADR-0008), and the upgrade lifecycle (ADR-0004 timelock, ADR-0005
//! migration, ADR-0006 compatibility ranges, plus the rollback path whose
//! terminal event is documented in `EVENTS.md`).
//!
//! Module layout:
//!
//! * [`types`] — shared types, constants and the consolidated
//!   [`types::ContractError`] taxonomy (`docs/error-codes.md`).
//! * [`storage`] — every durable read/write behind `StorageClient`.
//! * [`validation`] — input caps and the batch resource budgets.
//! * [`admin`] — role-shaped authentication helpers.
//! * [`relay_signer`] — authenticated wrappers over the relay-signer set.
//! * [`events`] — payload structs, topic constants, free emit helpers and the
//!   documented `EventEmitter` / `ContractEventEmitter` traits (#626).
//! * [`migration`] — schema diffing, the migration registry and the
//!   fail-closed pre-upgrade snapshot (#625).
//!
//! Tests are in-tree modules (see the `#[cfg(test)]` declarations below)
//! because the package only publishes a `cdylib`, so an integration crate
//! would have no rlib to link against.

#![cfg_attr(target_family = "wasm", no_std)]

mod admin;
mod events;
mod migration;
mod relay_signer;
mod storage;
mod types;
mod validation;

#[cfg(all(target_family = "wasm", feature = "size-gate-fixture"))]
mod size_gate_fixture;

pub use types::ContractError;

/// Legacy alias for the contract struct, kept so older tooling and the
/// conformance module can address the contract without churn.
pub use SynapseCoreContract as Contract;

/// Client alias matching [`Contract`].
pub type ContractClient<'a> = SynapseCoreContractClient<'a>;

/// Transaction-registry alias matching [`Contract`].
pub use SynapseCoreContract as Transaction;

/// Client alias matching [`Transaction`].
pub type TransactionClient<'a> = SynapseCoreContractClient<'a>;

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, String, Vec};

use storage::StorageClient;
use types::{
    AnchorTier, BondRecord, CallbackPayload, ContractError, ParamEntry,
    PendingRelaySigner, PendingUpgrade, PendingWithdrawal, RelaySignerSet, SlashEvidence,
    Transaction, TransactionStatus, TreasuryConfig, UnbondRequest, UpgradeCompatibility,
    UpgradeRecord, UpgradeSnapshot, MAX_BATCH_SIZE, MAX_RETRY_COUNT, SCHEMA_VERSION,
};
use validation::Validator;

/// The Synapse Core contract.
#[contract]
pub struct SynapseCoreContract;

/// Shared upgrade-path helpers used by `upgrade`, `finalize_upgrade` and
/// `upgrade_and_migrate`.
impl SynapseCoreContract {
    /// Overflow-free `floor(amount * fee_bps / 10_000)` (ADR-0008, Option B).
    ///
    /// With `amount = q * 10_000 + r` the fee is `q * bps + (r * bps) / 10_000`:
    /// `q * bps <= amount` and `r * bps < 10^8`, so the computation is exact
    /// for every positive `i128` where the naive product would overflow.
    /// Rounding is always down, so the protocol never over-charges.
    pub fn compute_fee(amount: i128, fee_bps: i128) -> i128 {
        if amount <= 0 || fee_bps <= 0 {
            return 0;
        }
        let bps = fee_bps.min(10_000);
        let quotient = amount / 10_000;
        let remainder = amount % 10_000;
        quotient
            .saturating_mul(bps)
            .saturating_add(remainder.saturating_mul(bps) / 10_000)
    }

    /// Overflow-free effective fee after a basis-point rebate (#145).
    fn effective_fee(amount: i128, rebate_bps: u32) -> i128 {
        let bps = rebate_bps as i128;
        let quotient = amount / 10_000;
        let remainder = amount % 10_000;
        let rebate = quotient
            .saturating_mul(bps)
            .saturating_add(remainder.saturating_mul(bps) / 10_000);
        amount.saturating_sub(rebate)
    }

    fn stored_admin(env: &Env) -> Result<Address, ContractError> {
        StorageClient::get_admin(env).ok_or(ContractError::NotInitialised)
    }

    fn primary_relay_signer(env: &Env) -> Result<Address, ContractError> {
        StorageClient::get_relay_signers(env)
            .first()
            .ok_or(ContractError::SignerSetEmpty)
    }

    fn require_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(env)?;
        admin::require_admin(env, caller, &admin)
    }

    fn require_relay_or_admin(env: &Env, caller: &Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(env)?;
        let relay = Self::primary_relay_signer(env)?;
        admin::require_relay_or_admin(env, caller, &admin, &relay)
    }

    fn require_relay_signer(env: &Env, caller: &Address) -> Result<(), ContractError> {
        let signers = StorageClient::get_relay_signers(env);
        admin::require_relay_signer(env, caller, &signers)
    }

    fn require_schema_version(env: &Env, expected: u32) -> Result<(), ContractError> {
        let (min, max) = StorageClient::schema_compat_range(env);
        if expected < min || expected > max {
            return Err(ContractError::SchemaVersionMismatch);
        }
        Ok(())
    }

    /// Capture and persist the pre-upgrade snapshot (#625).
    ///
    /// Returns the typed [`ContractError::SnapshotUnavailable`] when the live
    /// WASM hash or the recorded schema version is missing, so every upgrade
    /// path aborts before touching storage or swapping the WASM. Also records
    /// the snapshot as the rollback target for the upgrade that follows.
    fn snapshot_before_upgrade(env: &Env) -> Result<UpgradeSnapshot, ContractError> {
        let snapshot = UpgradeSnapshot::capture_and_store(env)?;
        StorageClient::set_previous_upgrade(env, &snapshot);
        Ok(snapshot)
    }

    /// Shared WASM-swap primitive: snapshot, swap, record history, emit.
    fn perform_upgrade(
        env: &Env,
        admin: &Address,
        new_wasm_hash: &BytesN<32>,
        schema_version: u32,
    ) -> Result<(), ContractError> {
        let snapshot = Self::snapshot_before_upgrade(env)?;
        env.deployer()
            .update_current_contract_wasm(new_wasm_hash.clone());
        StorageClient::set_current_wasm_hash(env, new_wasm_hash);
        StorageClient::set_schema_version(env, schema_version);
        StorageClient::append_upgrade_record(
            env,
            &UpgradeRecord {
                wasm_hash: snapshot.wasm_hash.clone(),
                schema_version: snapshot.schema_version,
                ledger: snapshot.captured_at_ledger,
                migrated: StorageClient::last_upgrade_migrated(env),
            },
        );
        EventEmitter::contract_upgraded(env, admin, new_wasm_hash, schema_version);
        Ok(())
    }

    fn fee_bps(env: &Env) -> i128 {
        StorageClient::get_param(env, &String::from_str(env, "base_fee_bps"))
            .map(|entry| entry.value)
            .unwrap_or(0)
    }

    fn param_u32(env: &Env, name: &str, default: u32) -> u32 {
        StorageClient::get_param(env, &String::from_str(env, name))
            .map(|entry| entry.value as u32)
            .unwrap_or(default)
    }

    fn slash_bps(env: &Env) -> u32 {
        Self::param_u32(env, "slash_bps", crate::types::DEFAULT_SLASH_BPS)
    }

    fn unbond_delay(env: &Env) -> u32 {
        Self::param_u32(env, "unbond_delay_ledgers", crate::types::DEFAULT_UNBOND_DELAY_LEDGERS)
    }
}

use events::{ContractEventEmitter, EventEmitter};

#[contractimpl]
impl SynapseCoreContract {
    // ─── Bootstrap and roles ────────────────────────────────────────────────

    /// Initialize the contract with its bootstrap admin and relay signer.
    ///
    /// Emits `init` exactly once; a second call fails with the consolidated
    /// already-exists error. The relay signer is stored in the legacy single
    /// slot, which ADR-0004's accessor lazily promotes into a one-of-one
    /// signer set.
    pub fn initialize(env: Env, admin: Address, relay_signer: Address) -> Result<(), ContractError> {
        if StorageClient::is_initialised(&env) {
            return Err(ContractError::AlreadyInitialised);
        }
        admin.require_auth();
        relay_signer.require_auth();
        StorageClient::initialize(&env, &admin, &relay_signer);
        StorageClient::set_current_wasm_hash(
            &env,
            &env.deployer().get_current_contract_wasm_hash(),
        );
        StorageClient::set_schema_version(&env, SCHEMA_VERSION);
        EventEmitter::initialised(&env, &admin, &relay_signer);
        Ok(())
    }

    /// Whether the contract has been initialized and serves requests.
    pub fn health(env: Env) -> bool {
        StorageClient::is_initialised(&env) && !StorageClient::is_paused(&env)
    }

    /// Contract revision, for diagnostics.
    pub fn version(env: Env) -> u32 {
        let _ = env;
        SCHEMA_VERSION
    }

    /// Live schema version of the installed WASM.
    pub fn schema_version(env: Env) -> u32 {
        StorageClient::live_schema_version(&env)
    }

    /// The stored admin address.
    pub fn admin(env: Env) -> Address {
        StorageClient::get_admin(&env).expect("contract not initialized")
    }

    /// The pending admin nominee of a two-step transfer, if any.
    pub fn pending_admin(env: Env) -> Option<Address> {
        StorageClient::get_pending_admin(&env)
    }

    /// The primary relay signer (first member of the effective set).
    pub fn relay_signer(env: Env) -> Address {
        StorageClient::get_relay_signers(&env)
            .first()
            .expect("contract not initialized")
    }

    /// The effective relay-signer set (ADR-0004), legacy fallback included.
    pub fn relay_signer_set(env: Env) -> RelaySignerSet {
        StorageClient::relay_signer_set(&env)
    }

    /// The effective relay approval threshold.
    pub fn relay_threshold(env: Env) -> u32 {
        StorageClient::relay_threshold(&env)
    }

    /// The relay-signer rotation timelock.
    pub fn relay_signer_delay(env: Env) -> u32 {
        StorageClient::get_relay_signer_delay(&env)
    }

    /// Whether the emergency pause is engaged.
    pub fn is_paused(env: Env) -> bool {
        StorageClient::is_paused(&env)
    }

    // ─── Admin transfer (two-step) ──────────────────────────────────────────

    /// Propose `nominee` as the next admin; replaces any pending proposal.
    pub fn propose_admin(env: Env, nominee: Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        StorageClient::set_pending_admin(&env, &Some(nominee.clone()));
        EventEmitter::admin_transfer_proposed(&env, &admin, &nominee);
        Ok(())
    }

    /// Accept a pending admin transfer as the nominee.
    pub fn accept_admin(env: Env, nominee: Address) -> Result<(), ContractError> {
        let pending = StorageClient::get_pending_admin(&env)
            .ok_or(ContractError::NoPendingAdminTransfer)?;
        admin::require_pending_admin(&env, &nominee, &pending)?;
        StorageClient::set_admin(&env, &nominee);
        StorageClient::set_pending_admin(&env, &None);
        EventEmitter::admin_transferred(&env, &pending, &nominee);
        Ok(())
    }

    // ─── Relay-signer set (ADR-0004) ───────────────────────────────────────

    /// Rotate the primary relay signer (admin-gated).
    pub fn set_relay_signer(env: Env, new_signer: Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let old = StorageClient::get_relay_signer(&env).unwrap_or_else(|| new_signer.clone());
        StorageClient::set_relay_signer(&env, &new_signer);
        let mut signers = StorageClient::get_relay_signers(&env);
        let mut present = false;
        for existing in signers.iter() {
            if existing == new_signer {
                present = true;
                break;
            }
        }
        if !present {
            signers.push_back(new_signer.clone());
        }
        env.storage().instance().set(&types::StorageKey::RelaySigners, &signers);
        EventEmitter::relay_signer_rotated(&env, &old, &new_signer);
        Ok(())
    }

    /// Append a signer to the N-of-M set (admin-gated; issue #624 leaves this
    /// path untouched apart from its event wiring).
    pub fn add_relay_signer(env: Env, signer: Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        relay_signer::add_relay_signer(&env, &admin, &signer)
    }

    /// Remove a signer from the N-of-M set (admin-gated).
    pub fn remove_relay_signer(env: Env, signer: Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        relay_signer::remove_relay_signer(&env, &admin, &signer)
    }

    /// Configure the relay approval threshold (admin-gated).
    ///
    /// Issue #624: rejected with the typed `SignerSetEmpty` error when the
    /// effective signer set — legacy one-of-one fallback included — is empty.
    pub fn set_relay_threshold(env: Env, threshold: u32) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        relay_signer::set_relay_threshold(&env, &admin, threshold)
    }

    /// Set the relay-signer rotation timelock (admin-gated).
    pub fn set_relay_signer_delay(env: Env, delay: u32) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_delay(delay)?;
        StorageClient::set_relay_signer_delay(&env, delay);
        Ok(())
    }

    /// Propose a timelocked relay-signer rotation (admin-gated).
    pub fn propose_relay_signer(env: Env, next: Address) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let delay = StorageClient::get_relay_signer_delay(&env);
        let eta = env.ledger().sequence().saturating_add(delay);
        StorageClient::set_pending_relay_signer(
            &env,
            &PendingRelaySigner {
                signer: next.clone(),
                eta_ledger: eta,
            },
        );
        EventEmitter::relay_signer_change_proposed(&env, &admin, &next, eta);
        Ok(())
    }

    /// Finalize a pending relay-signer rotation once its timelock elapsed.
    pub fn finalize_relay_signer(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let pending = StorageClient::get_pending_relay_signer(&env)
            .ok_or(ContractError::NoPendingChange)?;
        if env.ledger().sequence() < pending.eta_ledger {
            return Err(ContractError::TimelockNotElapsed);
        }
        Self::set_relay_signer(env.clone(), pending.signer)?;
        StorageClient::clear_pending_relay_signer(&env);
        Ok(())
    }

    /// Cancel a pending relay-signer rotation (admin-gated).
    pub fn cancel_relay_signer_change(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        if StorageClient::get_pending_relay_signer(&env).is_none() {
            return Err(ContractError::NoPendingChange);
        }
        StorageClient::clear_pending_relay_signer(&env);
        EventEmitter::relay_signer_change_cancelled(&env, &admin);
        Ok(())
    }

    /// Record a signer's approval of `call_id`; reports whether quorum was met.
    pub fn approve_relay_call(env: Env, call_id: u64, caller: Address) -> Result<bool, ContractError> {
        relay_signer::approve_relay_call(&env, call_id, &caller)
    }

    // ─── Transaction lifecycle ─────────────────────────────────────────────

    /// Register an anchor callback as a new `Pending` transaction.
    ///
    /// Order of checks: pause guard, relay-signer authorization, payload
    /// validation, idempotent replay (returns the original id and emits
    /// nothing), duplicate transaction id, then the durable write, the
    /// status-index update and the single `reg` event.
    pub fn register_callback(
        env: Env,
        payload: CallbackPayload,
    ) -> Result<String, ContractError> {
        if StorageClient::is_paused(&env) {
            return Err(ContractError::ContractPaused);
        }
        let relay = Self::primary_relay_signer(&env)?;
        relay.require_auth();
        Validator::validate_payload(&env, &payload)?;
        if let Some(tx_id) = StorageClient::get_idempotency_key(&env, &payload.idempotency_key) {
            return Ok(tx_id);
        }
        if StorageClient::transaction_exists(&env, &payload.transaction_id) {
            return Err(ContractError::DuplicateRequest);
        }
        let tx = StorageClient::new_transaction(&env, &payload, Some(relay.clone()));
        StorageClient::save_transaction(&env, &tx);
        StorageClient::set_idempotency_key(&env, &payload.idempotency_key, &tx.id);
        EventEmitter::transaction_registered(
            &env,
            &tx.id,
            &tx.stellar_account,
            tx.amount,
            &tx.asset_code,
            &tx.anchor_transaction_id,
        );
        Ok(tx.id)
    }

    /// Register a batch of callbacks; per-item `reg` events in input order,
    /// then the terminal `batch` summary event.
    pub fn batch_register_callback(
        env: Env,
        payloads: Vec<CallbackPayload>,
        caller: Address,
    ) -> Result<u32, ContractError> {
        Validator::validate_batch_size(payloads.len(), MAX_BATCH_SIZE)?;
        Self::require_relay_or_admin(&env, &caller)?;
        if Validator::batch_budget_exceeded(&payloads) {
            return Err(ContractError::BatchBudgetExceeded);
        }
        let mut accepted = 0_u32;
        let mut first = String::from_str(&env, "");
        let mut last = String::from_str(&env, "");
        for payload in payloads.iter() {
            if let Ok(tx_id) = Self::register_callback(env.clone(), payload.clone()) {
                if accepted == 0 {
                    first = tx_id.clone();
                }
                last = tx_id;
                accepted += 1;
            }
        }
        EventEmitter::batch_processed(&env, &caller, accepted, &first, &last);
        Ok(accepted)
    }

    /// Move a `Pending` transaction to `Processing`.
    pub fn start_processing(
        env: Env,
        tx_id: String,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[TransactionStatus::Pending, TransactionStatus::Retrying],
            TransactionStatus::Processing,
            None,
        )?;
        EventEmitter::status_changed(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Processing,
        );
        Ok(())
    }

    /// Complete a `Processing` transaction, recording its Stellar hash.
    ///
    /// Guaranteed order: `status`, then `done`, then the trailing `fee` event
    /// when a non-zero fee rate is configured (ADR-0008).
    pub fn complete_transaction(
        env: Env,
        tx_id: String,
        stellar_tx_hash: String,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        Validator::validate_stellar_hash(&stellar_tx_hash)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        StorageClient::set_stellar_tx_hash(&env, &tx_id, &stellar_tx_hash);
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[TransactionStatus::Processing],
            TransactionStatus::Completed,
            None,
        )?;
        ContractEventEmitter::emit_status_then_done(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Completed,
            &stellar_tx_hash,
        );
        let fee = Self::compute_fee(previous.amount, Self::fee_bps(&env));
        if fee > 0 {
            let balance = StorageClient::treasury_balance(&env)
                .checked_add(fee)
                .ok_or(ContractError::ArithmeticOverflow)?;
            StorageClient::set_treasury_balance(&env, balance);
            StorageClient::set_treasury_accrued(
                &env,
                StorageClient::get_treasury_accrued(&env)
                    .checked_add(fee)
                    .ok_or(ContractError::ArithmeticOverflow)?,
            );
            EventEmitter::fee_accrued(&env, &tx_id, fee, balance);
        }
        Ok(())
    }

    /// Fail a transaction from any non-terminal state; emits `status` then
    /// `fail`.
    pub fn fail_transaction(
        env: Env,
        tx_id: String,
        reason: String,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        Validator::validate_reason(&reason)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[
                TransactionStatus::Pending,
                TransactionStatus::Processing,
                TransactionStatus::Retrying,
            ],
            TransactionStatus::Failed,
            Some(reason.clone()),
        )?;
        ContractEventEmitter::emit_status_then_fail(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Failed,
            &reason,
        );
        Ok(())
    }

    /// Cancel a transaction from `Pending`/`Processing`; emits `status` then
    /// `cancel`.
    pub fn cancel_transaction(
        env: Env,
        tx_id: String,
        reason: String,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        Validator::validate_reason(&reason)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[
                TransactionStatus::Pending,
                TransactionStatus::Processing,
                TransactionStatus::Retrying,
            ],
            TransactionStatus::Cancelled,
            Some(reason.clone()),
        )?;
        ContractEventEmitter::emit_status_then_cancel(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Cancelled,
            &reason,
        );
        Ok(())
    }

    /// Re-open a `Failed` transaction for another attempt.
    pub fn retry_transaction(
        env: Env,
        tx_id: String,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        let tx = StorageClient::consume_retry(&env, &tx_id)?;
        EventEmitter::status_changed(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Retrying,
        );
        EventEmitter::transaction_retried(&env, &tx_id, tx.retry_count.min(MAX_RETRY_COUNT), &caller);
        Ok(())
    }

    /// Record a partial settlement for a transaction.
    pub fn settle_partially(
        env: Env,
        tx_id: String,
        settled_amount: i128,
    ) -> Result<(), ContractError> {
        let mut tx = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        Validator::validate_amount(settled_amount)?;
        let total = tx.settled_amount.unwrap_or(0);
        tx.settled_amount = Some(
            total
                .checked_add(settled_amount)
                .ok_or(ContractError::ArithmeticOverflow)?,
        );
        tx.updated_at_ledger = env.ledger().sequence();
        StorageClient::save_transaction(&env, &tx);
        EventEmitter::transaction_partially_settled(&env, &tx_id, settled_amount);
        Ok(())
    }

    /// Load a transaction record by id.
    pub fn get_transaction(env: Env, tx_id: String) -> Transaction {
        StorageClient::get_transaction(&env, &tx_id).expect("transaction not found")
    }

    /// Load a transaction's current status.
    pub fn get_status(env: Env, tx_id: String) -> TransactionStatus {
        StorageClient::get_status(&env, &tx_id).expect("transaction not found")
    }

    /// Page through the transactions currently in `status` (#24).
    pub fn get_transactions_by_status(
        env: Env,
        status: TransactionStatus,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Transaction>, ContractError> {
        StorageClient::get_transactions_by_status(&env, &status, offset, limit)
    }

    /// Whether an idempotency key has been consumed.
    pub fn is_duplicate(env: Env, key: String) -> bool {
        StorageClient::is_duplicate(&env, &key)
    }

    /// The forwarding route set for a transaction, if any.
    pub fn get_forwarding_route(env: Env, tx_id: String) -> Option<u64> {
        StorageClient::get_forwarding_route(&env, &tx_id)
    }

    /// Set (or clear, with `0`) a transaction's forwarding route; the `fwd`
    /// event is the strictly-last event of the invocation (#63).
    pub fn set_forwarding_route(
        env: Env,
        tx_id: String,
        route: u64,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_or_admin(&env, &caller)?;
        if StorageClient::get_transaction(&env, &tx_id).is_none() {
            return Err(ContractError::TransactionNotFound);
        }
        let cleared = route == 0;
        StorageClient::set_forwarding_route(&env, &tx_id, if cleared { None } else { Some(route) });
        if !cleared {
            EventEmitter::forwarding_intent(&env, &tx_id, route, &caller);
        }
        Ok(())
    }

    /// The transaction a merged duplicate was folded into, if any (#63/#66).
    pub fn get_merged_into(env: Env, tx_id: String) -> Option<String> {
        StorageClient::get_merged_into(&env, &tx_id)
    }

    /// Merge a duplicate transaction into its primary (#63/#66/#302).
    ///
    /// Emits `status` (retiring the duplicate) and then `merged`; the merged
    /// duplicate is excluded from status-based bulk queries but stays
    /// queryable by id.
    pub fn merge_duplicate_transactions(
        env: Env,
        primary: String,
        duplicate: String,
        caller: Address,
        reason: String,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        Validator::validate_reason(&reason)?;
        if primary == duplicate {
            return Err(ContractError::MergeSelf);
        }
        let dup = StorageClient::get_transaction(&env, &duplicate)
            .ok_or(ContractError::TransactionNotFound)?;
        if dup.merged_into.is_some() {
            return Err(ContractError::AlreadyMerged);
        }
        if StorageClient::get_transaction(&env, &primary).is_none() {
            return Err(ContractError::TransactionNotFound);
        }
        StorageClient::transition_status(
            &env,
            &duplicate,
            &[
                TransactionStatus::Pending,
                TransactionStatus::Processing,
                TransactionStatus::Retrying,
                TransactionStatus::Disputed,
            ],
            TransactionStatus::Merged,
            Some(reason.clone()),
        )?;
        StorageClient::set_merged_into(&env, &duplicate, &primary);
        StorageClient::set_forwarding_route(&env, &duplicate, None);
        EventEmitter::transaction_merged(&env, &primary, &duplicate, &reason, &caller);
        Ok(())
    }

    /// Raise a dispute against a transaction (#80).
    pub fn dispute_transaction(
        env: Env,
        tx_id: String,
        caller: Address,
        reason: String,
    ) -> Result<(), ContractError> {
        caller.require_auth();
        Validator::validate_reason(&reason)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[
                TransactionStatus::Pending,
                TransactionStatus::Processing,
                TransactionStatus::Retrying,
            ],
            TransactionStatus::Disputed,
            Some(reason.clone()),
        )?;
        StorageClient::push_dispute(&env, &tx_id);
        EventEmitter::status_changed(
            &env,
            &tx_id,
            previous.status,
            TransactionStatus::Disputed,
        );
        EventEmitter::dispute_raised(&env, &tx_id, &reason, &caller);
        Ok(())
    }

    /// Resolve a dispute (#80); emits `dsprslvd` after the status event.
    pub fn resolve_dispute(
        env: Env,
        tx_id: String,
        upheld: bool,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        let previous = StorageClient::get_transaction(&env, &tx_id)
            .ok_or(ContractError::TransactionNotFound)?;
        if previous.status != TransactionStatus::Disputed {
            return Err(ContractError::DisputeClosed);
        }
        let target = if upheld {
            TransactionStatus::Failed
        } else {
            TransactionStatus::Completed
        };
        StorageClient::transition_status(
            &env,
            &tx_id,
            &[TransactionStatus::Disputed],
            target.clone(),
            None,
        )?;
        EventEmitter::status_changed(&env, &tx_id, previous.status, target);
        EventEmitter::dispute_resolved(&env, &tx_id, upheld, &caller);
        Ok(())
    }

    /// The dispute queue, oldest first.
    pub fn get_dispute_queue(env: Env) -> Vec<String> {
        StorageClient::get_dispute_queue(&env)
    }

    // ─── Pause ─────────────────────────────────────────────────────────────

    /// Engage the emergency pause (admin-gated, issue #25).
    pub fn pause(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        StorageClient::set_paused(&env, true);
        EventEmitter::pause_toggled(&env, true, &admin);
        Ok(())
    }

    /// Release the emergency pause (admin-gated).
    pub fn unpause(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        StorageClient::set_paused(&env, false);
        EventEmitter::pause_toggled(&env, false, &admin);
        Ok(())
    }

    // ─── Param registry / ceilings / tiers (Wave 2) ─────────────────────────

    /// Set a registry parameter (admin-gated; #146 and ADR-0008).
    pub fn set_param(env: Env, name: String, value: i128) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_param_name(&name)?;
        Validator::validate_param_value(name.to_string().as_str(), value)?;
        if name.to_string().as_str() == "global_max_amount" {
            StorageClient::set_global_max_amount(&env, value);
        } else {
            StorageClient::set_param(&env, &name, value);
        }
        EventEmitter::param_set(&env, &admin, &name, value);
        Ok(())
    }

    /// Read a registry parameter.
    pub fn get_param(env: Env, name: String) -> ParamEntry {
        StorageClient::get_param(&env, &name).expect("parameter not found")
    }

    /// Read the global amount ceiling (#169).
    pub fn get_global_max_amount(env: Env) -> i128 {
        StorageClient::get_global_max_amount(&env)
    }

    /// Read the applicable ceiling for an anchor (#169): the lower of the
    /// per-anchor and the global ceiling.
    pub fn get_amount_ceiling(env: Env, anchor: String) -> i128 {
        StorageClient::get_amount_ceiling(&env, &anchor)
    }

    /// Set a per-anchor amount ceiling (admin-gated; #169).
    pub fn set_anchor_amount_ceiling(
        env: Env,
        anchor: String,
        amount: i128,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_amount(amount)?;
        StorageClient::set_anchor_amount_ceiling(&env, &anchor, amount);
        Ok(())
    }

    /// Set an anchor tier (admin-gated; #145).
    pub fn set_anchor_tier(
        env: Env,
        anchor: Address,
        rebate_bps: u32,
        label: String,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_rebate_bps(rebate_bps)?;
        Validator::validate_tier_label(&label)?;
        let tier = AnchorTier {
            rebate_bps,
            label: label.clone(),
            updated_at_ledger: env.ledger().sequence(),
        };
        StorageClient::set_anchor_tier(&env, &anchor, &tier);
        EventEmitter::anchor_tier_set(&env, &admin, &anchor, rebate_bps, &label);
        Ok(())
    }

    /// Read an anchor tier.
    pub fn get_anchor_tier(env: Env, anchor: Address) -> Result<AnchorTier, ContractError> {
        StorageClient::get_anchor_tier(&env, &anchor).ok_or(ContractError::AnchorTierNotFound)
    }

    /// Compute the effective fee for an anchor after its rebate (#145).
    ///
    /// Emits the `rebate` event with the base and effective fee so accounting
    /// can reconcile off-chain; returns the effective fee.
    pub fn compute_effective_fee(
        env: Env,
        anchor: Address,
        amount: i128,
    ) -> Result<i128, ContractError> {
        Validator::validate_amount(amount)?;
        let tier = StorageClient::get_anchor_tier(&env, &anchor);
        let rebate_bps = tier.as_ref().map(|t| t.rebate_bps).unwrap_or(0);
        let effective = Self::effective_fee(amount, rebate_bps);
        EventEmitter::fee_rebate_computed(&env, &anchor, amount, rebate_bps, effective);
        Ok(effective)
    }

    // ─── Collateral bonds / slashing (#143, #144) ───────────────────────────

    /// Bond collateral (auth: the bonding signer).
    pub fn bond_collateral(
        env: Env,
        signer: Address,
        amount: i128,
    ) -> Result<(), ContractError> {
        signer.require_auth();
        Validator::validate_amount(amount)?;
        let existing = StorageClient::get_bond_record(&env, &signer);
        let total = existing
            .map(|record| record.amount)
            .unwrap_or(0)
            .checked_add(amount)
            .ok_or(ContractError::ArithmeticOverflow)?;
        StorageClient::set_bond_record(
            &env,
            &BondRecord {
                signer: signer.clone(),
                amount: total,
                bonded_at_ledger: env.ledger().sequence(),
            },
        );
        EventEmitter::collateral_bonded(&env, &signer, amount, total);
        Ok(())
    }

    /// Read a signer's bond record.
    pub fn get_bond_record(env: Env, signer: Address) -> Option<BondRecord> {
        StorageClient::get_bond_record(&env, &signer)
    }

    /// Request an unbond; claimable after the configured delay (#143).
    pub fn unbond_collateral(
        env: Env,
        signer: Address,
        amount: i128,
    ) -> Result<(), ContractError> {
        signer.require_auth();
        Validator::validate_amount(amount)?;
        let record = StorageClient::get_bond_record(&env, &signer)
            .ok_or(ContractError::InsufficientBond)?;
        if amount > record.amount {
            return Err(ContractError::InsufficientBond);
        }
        if StorageClient::get_unbond_request(&env, &signer).is_some() {
            return Err(ContractError::UnbondAlreadyPending);
        }
        let claimable_at = env.ledger().sequence().saturating_add(Self::unbond_delay(&env));
        StorageClient::set_unbond_request(
            &env,
            &UnbondRequest {
                signer: signer.clone(),
                amount,
                claimable_at_ledger: claimable_at,
            },
        );
        let remaining = record.amount - amount;
        StorageClient::set_bond_record(
            &env,
            &BondRecord {
                signer: signer.clone(),
                amount: remaining,
                bonded_at_ledger: record.bonded_at_ledger,
            },
        );
        EventEmitter::collateral_unbond_requested(&env, &signer, amount, claimable_at);
        Ok(())
    }

    /// Read a signer's pending unbond request.
    pub fn get_unbond_request(env: Env, signer: Address) -> Option<UnbondRequest> {
        StorageClient::get_unbond_request(&env, &signer)
    }

    /// Claim a matured unbond (#143).
    pub fn claim_unbond(env: Env, signer: Address) -> Result<(), ContractError> {
        signer.require_auth();
        let request = StorageClient::get_unbond_request(&env, &signer)
            .ok_or(ContractError::NoPendingUnbond)?;
        if env.ledger().sequence() < request.claimable_at_ledger {
            return Err(ContractError::UnbondDelayNotElapsed);
        }
        StorageClient::remove_unbond_request(&env, &signer);
        if let Some(record) = StorageClient::get_bond_record(&env, &signer) {
            if record.amount == 0 {
                StorageClient::remove_bond_record(&env, &signer);
            }
        }
        EventEmitter::unbond_claimed(&env, &signer, request.amount);
        Ok(())
    }

    /// Slash a signer's bond on conflicting callback evidence (#144).
    pub fn slash_signer(
        env: Env,
        signer: Address,
        evidence: SlashEvidence,
        caller: Address,
    ) -> Result<(), ContractError> {
        Self::require_admin(&env, &caller)?;
        if evidence.payload_a.transaction_id != evidence.tx_id
            || evidence.payload_b.transaction_id != evidence.tx_id
            || evidence.payload_a.idempotency_key == evidence.payload_b.idempotency_key
        {
            return Err(ContractError::InvalidSlashEvidence);
        }
        let record = StorageClient::get_bond_record(&env, &signer)
            .ok_or(ContractError::InsufficientBond)?;
        let bps = Self::slash_bps(&env) as i128;
        let slashed = Self::compute_fee(record.amount, bps);
        let remaining = record.amount - slashed;
        if remaining == 0 {
            StorageClient::remove_bond_record(&env, &signer);
            StorageClient::remove_unbond_request(&env, &signer);
        } else {
            StorageClient::set_bond_record(
                &env,
                &BondRecord {
                    signer: signer.clone(),
                    amount: remaining,
                    bonded_at_ledger: record.bonded_at_ledger,
                },
            );
        }
        EventEmitter::signer_slashed(
            &env,
            &signer,
            &caller,
            &evidence.tx_id,
            slashed,
            remaining,
        );
        Ok(())
    }

    // ─── Treasury / withdrawals (ADR-0008) ──────────────────────────────────

    /// The treasury accounting balance.
    pub fn treasury_balance(env: Env) -> i128 {
        StorageClient::treasury_balance(&env)
    }

    /// The derived treasury configuration, when both epoch params are set.
    pub fn treasury_config(env: Env) -> Option<TreasuryConfig> {
        StorageClient::treasury_config(&env)
    }

    /// The pending treasury withdrawal, if any.
    pub fn pending_withdrawal(env: Env) -> Option<PendingWithdrawal> {
        StorageClient::get_pending_withdrawal(&env)
    }

    /// Propose a treasury withdrawal (admin-gated; #142).
    pub fn propose_withdrawal(
        env: Env,
        amount: i128,
        destination: Address,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_withdrawal_amount(amount)?;
        StorageClient::treasury_config(&env).ok_or(ContractError::TreasuryNotConfigured)?;
        StorageClient::set_pending_withdrawal(
            &env,
            &PendingWithdrawal {
                amount,
                destination: destination.clone(),
                proposer: admin.clone(),
            },
        );
        EventEmitter::withdrawal_proposed(&env, &admin, amount, &destination);
        Ok(())
    }

    /// Co-authorize and execute the pending withdrawal (relay-gated; #142).
    pub fn authorize_withdrawal(
        env: Env,
        caller: Address,
        amount: i128,
        destination: Address,
    ) -> Result<(), ContractError> {
        Self::require_relay_signer(&env, &caller)?;
        let pending = StorageClient::get_pending_withdrawal(&env)
            .ok_or(ContractError::NoPendingWithdrawal)?;
        if pending.amount != amount || pending.destination != destination {
            return Err(ContractError::WithdrawalProposalMismatch);
        }
        let balance = StorageClient::treasury_balance(&env);
        if amount > balance {
            return Err(ContractError::InsufficientTreasuryBalance);
        }
        let config = StorageClient::treasury_config(&env)
            .ok_or(ContractError::TreasuryNotConfigured)?;
        let now = env.ledger().sequence();
        let epoch_expired = match StorageClient::epoch_start(&env) {
            Some(start) => now >= start.saturating_add(config.epoch_length),
            None => true,
        };
        if epoch_expired {
            StorageClient::reset_epoch(&env);
        }
        let withdrawn = StorageClient::epoch_withdrawn(&env);
        if withdrawn
            .checked_add(amount)
            .ok_or(ContractError::ArithmeticOverflow)?
            > config.epoch_cap
        {
            return Err(ContractError::WithdrawalCapExceeded);
        }
        StorageClient::set_epoch_withdrawn(&env, withdrawn + amount);
        StorageClient::set_treasury_balance(&env, balance - amount);
        StorageClient::remove_pending_withdrawal(&env);
        EventEmitter::withdrawal_executed(
            &env,
            &caller,
            amount,
            &destination,
            balance - amount,
        );
        Ok(())
    }

    // ─── Upgrade lifecycle (ADR-0003/0004/0005/0006) ──────────────────────

    /// Immediate in-place WASM upgrade (emergency path; ADR-0003/0006).
    ///
    /// Fails closed on the schema guard, on snapshot capture (#625) and on
    /// the host swap; emits `upgrade` only after the swap succeeded.
    pub fn upgrade(
        env: Env,
        new_wasm_hash: BytesN<32>,
        expected_schema_version: u32,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Self::require_schema_version(&env, expected_schema_version)?;
        Self::perform_upgrade(&env, &admin, &new_wasm_hash, expected_schema_version)
    }

    /// Upgrade and run a registered migration first (ADR-0005).
    ///
    /// Snapshot capture happens before the migration runs; a failing
    /// migration aborts the invocation, so the marker write, the snapshot and
    /// the WASM swap roll back together. The `migrate` event precedes the
    /// `upgrade` event.
    pub fn upgrade_and_migrate(
        env: Env,
        new_wasm_hash: BytesN<32>,
        expected_schema_version: u32,
        migration_id: u32,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Self::require_schema_version(&env, expected_schema_version)?;
        Self::snapshot_before_upgrade(&env)?;
        migration::MigrationRegistry::run(&env, migration_id)?;
        EventEmitter::migration_executed(&env, migration_id, &admin);
        Self::perform_upgrade(&env, &admin, &new_wasm_hash, expected_schema_version)
    }

    /// Read-only upgrade compatibility probe (ADR-0006).
    pub fn simulate_upgrade(
        env: Env,
        caller: Address,
        new_wasm_hash: BytesN<32>,
        expected_schema_version: u32,
    ) -> Result<UpgradeCompatibility, ContractError> {
        caller.require_auth();
        let _ = new_wasm_hash;
        if StorageClient::get_admin(&env).is_none() {
            return Ok(UpgradeCompatibility::NotInitialised);
        }
        let admin = Self::stored_admin(&env)?;
        if caller != admin {
            return Ok(UpgradeCompatibility::CallerNotAdmin);
        }
        let (min, max) = StorageClient::schema_compat_range(&env);
        if expected_schema_version < min || expected_schema_version > max {
            return Ok(UpgradeCompatibility::SchemaVersionMismatch);
        }
        Ok(UpgradeCompatibility::Compatible)
    }

    /// Propose a timelocked upgrade (admin-gated; ADR-0004).
    pub fn propose_upgrade(
        env: Env,
        new_wasm_hash: BytesN<32>,
        expected_schema_version: u32,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Self::require_schema_version(&env, expected_schema_version)?;
        let eta = env
            .ledger()
            .sequence()
            .saturating_add(StorageClient::get_upgrade_delay(&env));
        StorageClient::set_pending_upgrade(
            &env,
            &PendingUpgrade {
                wasm_hash: new_wasm_hash.clone(),
                expected_schema_version,
                eta_ledger: eta,
            },
        );
        EventEmitter::upgrade_proposed(
            &env,
            &admin,
            &new_wasm_hash,
            expected_schema_version,
            eta,
        );
        Ok(())
    }

    /// Finalize a pending upgrade once its timelock elapsed (ADR-0004).
    ///
    /// `up_fin` is the terminal event of the flow, emitted strictly after the
    /// swap's `upgrade` event.
    pub fn finalize_upgrade(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let pending = StorageClient::get_pending_upgrade(&env)
            .ok_or(ContractError::NoPendingChange)?;
        if env.ledger().sequence() < pending.eta_ledger {
            return Err(ContractError::TimelockNotElapsed);
        }
        Self::perform_upgrade(
            &env,
            &admin,
            &pending.wasm_hash,
            pending.expected_schema_version,
        )?;
        StorageClient::clear_pending_upgrade(&env);
        EventEmitter::upgrade_finalized(
            &env,
            &admin,
            &pending.wasm_hash,
            pending.expected_schema_version,
        );
        Ok(())
    }

    /// Cancel a pending upgrade (admin-gated; ADR-0004).
    pub fn cancel_upgrade(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let pending = StorageClient::get_pending_upgrade(&env)
            .ok_or(ContractError::NoPendingChange)?;
        StorageClient::clear_pending_upgrade(&env);
        EventEmitter::upgrade_cancelled(&env, &admin, &pending.wasm_hash);
        Ok(())
    }

    /// The pending timelocked upgrade, if any.
    pub fn get_pending_upgrade(env: Env) -> Option<PendingUpgrade> {
        StorageClient::get_pending_upgrade(&env)
    }

    /// Set the upgrade timelock (admin-gated; ADR-0004).
    pub fn set_upgrade_delay(env: Env, delay: u32) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        Validator::validate_delay(delay)?;
        StorageClient::set_upgrade_delay(&env, delay);
        Ok(())
    }

    /// The configured upgrade timelock.
    pub fn upgrade_delay(env: Env) -> u32 {
        StorageClient::get_upgrade_delay(&env)
    }

    /// Seed the recorded installed-WASM hash (admin-gated test/diagnostic
    /// hook) so upgrade and snapshot bookkeeping has a starting point.
    pub fn register_installed_wasm(
        env: Env,
        wasm_hash: BytesN<32>,
    ) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        StorageClient::set_current_wasm_hash(&env, &wasm_hash);
        StorageClient::set_schema_version(&env, SCHEMA_VERSION);
        Ok(())
    }

    /// The recorded pre-upgrade snapshot, if any.
    pub fn previous_upgrade(env: Env) -> Option<UpgradeSnapshot> {
        StorageClient::get_previous_upgrade(&env)
    }

    /// Whether the last recorded upgrade also ran a storage migration.
    pub fn last_upgrade_migrated(env: Env) -> bool {
        StorageClient::last_upgrade_migrated(&env)
    }

    /// The rolling pre-upgrade history ring (#97).
    pub fn get_upgrade_history(env: Env) -> Vec<UpgradeRecord> {
        StorageClient::get_upgrade_history(&env)
    }

    /// Roll back the last upgrade (#102/#314; terminal `rollback` event #627).
    ///
    /// Refused with the consolidated not-found code when no snapshot exists,
    /// and with the state-conflict code when the recorded upgrade ran a
    /// migration and is therefore not reversible (ADR-0005). On success the
    /// previous WASM hash and schema version are restored and the `rollback`
    /// event is emitted as the terminal event of the path.
    pub fn rollback_upgrade(env: Env) -> Result<(), ContractError> {
        let admin = Self::stored_admin(&env)?;
        admin::require_admin(&env, &admin, &admin)?;
        let snapshot = StorageClient::get_previous_upgrade(&env)
            .ok_or(ContractError::NothingToRollback)?;
        if StorageClient::last_upgrade_migrated(&env) {
            return Err(ContractError::UpgradeNotReversible);
        }
        env.deployer()
            .update_current_contract_wasm(snapshot.wasm_hash.clone());
        StorageClient::set_current_wasm_hash(&env, &snapshot.wasm_hash);
        StorageClient::set_schema_version(&env, snapshot.schema_version);
        StorageClient::set_last_upgrade_migrated(&env, false);
        StorageClient::set_previous_upgrade(&env, &snapshot);
        EventEmitter::upgrade_rolled_back(
            &env,
            &admin,
            &snapshot.wasm_hash,
            snapshot.schema_version,
        );
        Ok(())
    }
}

// ─── Test module wiring ──────────────────────────────────────────────────────
//
// In-tree test modules (the package publishes only a `cdylib`, so external
// integration crates have no rlib to link against). `schema_ci` carries the
// schema-version ↔ migrations.toml gate, and the bench modules assert the
// event-cost and resource-budget ceilings consumed by `make bench` and
// `scripts/check_resource_budget.sh`.

#[cfg(test)]
mod bench_events;
#[cfg(test)]
mod bench_resources;
#[cfg(test)]
mod schema_ci;
#[cfg(test)]
mod test_accepted_risks;
#[cfg(test)]
mod test_amount_ceiling;
#[cfg(test)]
mod test_batch_budget;
#[cfg(test)]
mod test_boundaries;
#[cfg(test)]
mod test_dispute_queue;
#[cfg(test)]
mod test_event_snapshots;
#[cfg(test)]
mod test_events_conformance;
#[cfg(test)]
mod test_fee_treasury;
#[cfg(test)]
mod test_pause;
#[cfg(test)]
mod test_profile_diff;
#[cfg(test)]
mod test_recovery;
#[cfg(test)]
mod test_rotation_chaos;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod test_upgrade_safety;
#[cfg(test)]
mod test_wave2;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_auth_adversarial;
#[cfg(test)]
mod tests_hot_path;
#[cfg(test)]
mod tests_invariants;
#[cfg(test)]
mod tests_state_machine;
#[cfg(test)]
mod test_wave;

#[cfg(test)]
mod error_codes {
    /// Completeness check for the consolidated `ContractError` taxonomy,
    /// mirroring the table in `docs/error-codes.md`: every variant exposes a
    /// stable code, a category and the two triage flags, and the enum stays
    /// inside Soroban's 50-case budget. Concept aliases resolve to the same
    /// code as their consolidated variant.
    use crate::types::{
        ContractError, ErrorCategory, MAX_CONTRACT_ERROR_VARIANTS,
        CONTRACT_ERROR_VARIANT_COUNT,
    };

    #[test]
    fn every_variant_exposes_code_category_and_triage_flags() {
        let variants = [
            ContractError::Unauthorized,
            ContractError::NotFound,
            ContractError::InvalidInput,
            ContractError::AlreadyExists,
            ContractError::InsufficientFunds,
            ContractError::DisputeClosed,
            ContractError::StateConflict,
            ContractError::Internal,
            ContractError::ContractPaused,
            ContractError::AmountCeilingExceeded,
            ContractError::BatchBudgetExceeded,
            ContractError::SnapshotUnavailable,
            ContractError::SignerSetEmpty,
            ContractError::WithdrawalProposalMismatch,
            ContractError::WithdrawalCapExceeded,
        ];
        assert_eq!(variants.len(), CONTRACT_ERROR_VARIANT_COUNT);
        let mut codes: std::vec::Vec<u32> = std::vec::Vec::new();
        for variant in variants.iter() {
            let context = variant.context();
            assert_eq!(context.category, variant.category());
            assert_eq!(context.retry_safe, variant.retry_safe());
            assert_eq!(context.alert_worthy, variant.alert_worthy());
            assert_eq!(context.subject, 0);
            codes.push(variant.code());
        }
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), variants.len(), "codes must be unique");
        assert!(CONTRACT_ERROR_VARIANT_COUNT <= MAX_CONTRACT_ERROR_VARIANTS);
    }

    #[test]
    fn consolidated_concept_aliases_share_their_variant_code() {
        assert_eq!(ContractError::Unauthorised.code(), ContractError::Unauthorized.code());
        assert_eq!(ContractError::NotAuthorized.code(), ContractError::Unauthorized.code());
        assert_eq!(
            ContractError::TransactionNotFound.code(),
            ContractError::NotFound.code()
        );
        assert_eq!(
            ContractError::NothingToRollback.code(),
            ContractError::NotFound.code()
        );
        assert_eq!(
            ContractError::InvalidStatusTransition.code(),
            ContractError::StateConflict.code()
        );
        assert_eq!(
            ContractError::TimelockNotElapsed.code(),
            ContractError::StateConflict.code()
        );
        assert_eq!(
            ContractError::UpgradeNotReversible.code(),
            ContractError::StateConflict.code()
        );
        assert_eq!(
            ContractError::SignerAlreadyExists.code(),
            ContractError::AlreadyExists.code()
        );
        assert_eq!(
            ContractError::SnapshotUnavailable.category(),
            ErrorCategory::Internal
        );
        assert_eq!(
            ContractError::SignerSetEmpty.category(),
            ErrorCategory::State
        );
    }
}
