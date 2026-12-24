//! Storage helpers.
//!
//! Singleton config (admin, relay signer, pending admin, guardian, pause flag
//! and reason, initialisation flag, treasury balance) lives in instance
//! storage; per-transaction records and tag lists live in persistent storage
//! keyed by transaction id.
//!
//! `add_transaction_tag` enforces `MAX_TAGS_PER_TRANSACTION` (issue #471): on
//! overflow it emits a `taglimit` event carrying the supplied count and the
//! limit, then returns `ContractError::TagLimitExceeded`.

use soroban_sdk::{Address, Env, String, Vec};

use crate::events::emit_tag_limit_exceeded;
use crate::types::{ContractError, DataKey, Transaction, MAX_TAGS_PER_TRANSACTION};

/// Read the admin address, if set.
pub fn get_admin(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::Admin)
}

/// Store the admin address.
pub fn set_admin(env: &Env, admin: Address) {
    env.storage().instance().set(&DataKey::Admin, &admin);
}

/// Read the relay signer, if set.
pub fn get_relay_signer(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::RelaySigner)
}

/// Returns the current treasury balance, defaulting to `0` when no balance has
/// been recorded yet.
///
/// Use [`get_treasury_balance_checked`] in withdrawal paths where a missing
/// balance entry must surface as an error rather than silently proceeding as
/// though the balance is zero (issue #481).
pub fn treasury_balance(env: &Env) -> i128 {
    env.storage()
        .instance()
        .set(&DataKey::RelaySigner, &relay_signer);
}

/// Returns the current treasury balance, surfacing a read failure as
/// [`ContractError::TreasuryReadError`] instead of swallowing it (issue #481).
///
/// Callers on the withdrawal path **must** use this function so that a storage
/// read failure is propagated to the caller rather than causing a withdrawal to
/// proceed against an incorrect zero balance.
///
/// # Errors
/// - [`ContractError::TreasuryReadError`] when the balance entry cannot be
///   read from storage.
pub fn get_treasury_balance_checked(
    env: &Env,
) -> Result<i128, crate::types::ContractError> {
    env.storage()
        .instance()
        .get(&TreasuryKey::TreasuryBalance)
        .ok_or(crate::types::ContractError::TreasuryReadError)
}

/// Persists the treasury balance.
pub fn set_treasury_balance(env: &Env, balance: i128) {
    env.storage()
        .instance()
        .set(&DataKey::PendingAdmin, &pending);
}

/// Clear the pending admin.
pub fn clear_pending_admin(env: &Env) {
    env.storage().instance().remove(&DataKey::PendingAdmin);
}

/// Read the guardian, if set.
pub fn get_guardian(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::Guardian)
}

/// Store the guardian.
pub fn set_guardian(env: &Env, guardian: Address) {
    env.storage().instance().set(&DataKey::Guardian, &guardian);
}

/// Whether the contract has been initialised.
pub fn is_initialised(env: &Env) -> bool {
    env.storage().instance().has(&DataKey::Initialised)
}

/// Mark the contract initialised.
pub fn set_initialised(env: &Env) {
    env.storage().instance().set(&DataKey::Initialised, &true);
}

/// Whether the contract is paused (default unpaused).
pub fn is_paused(env: &Env) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::Paused)
        .unwrap_or(false)
}

/// Set the pause flag.
pub fn set_paused(env: &Env, paused: bool) {
    env.storage().instance().set(&DataKey::Paused, &paused);
}

/// Read the pause reason, if any (absent means no reason recorded).
pub fn get_pause_reason(env: &Env) -> Option<String> {
    env.storage().instance().get(&DataKey::PauseReason)
}

/// Record the pause reason.
pub fn set_pause_reason(env: &Env, reason: String) {
    env.storage().instance().set(&DataKey::PauseReason, &reason);
}

/// Clear any recorded pause reason.
pub fn clear_pause_reason(env: &Env) {
    if env.storage().instance().has(&DataKey::PauseReason) {
        env.storage().instance().remove(&DataKey::PauseReason);
    }
}

/// Read the treasury balance (default 0).
pub fn get_treasury_balance(env: &Env) -> i128 {
    env.storage()
        .instance()
        .get(&DataKey::TreasuryBalance)
        .unwrap_or(0)
}

/// Store the treasury balance.
pub fn set_treasury_balance(env: &Env, balance: i128) {
    env.storage()
        .instance()
        .set(&DataKey::TreasuryBalance, &balance);
}

/// Persist a transaction.
pub fn save_transaction(env: &Env, tx: Transaction) {
    env.storage()
        .persistent()
        .set(&DataKey::Transaction(tx.id), &tx);
}

/// Whether a transaction exists.
pub fn transaction_exists(env: &Env, tx_id: u64) -> bool {
    env.storage().persistent().has(&DataKey::Transaction(tx_id))
}

/// Persists the admin address.
///
/// # Arguments
/// * `env` - The contract environment.
/// * `admin` - The address to set as admin.

/// Returns `true` if a transaction with `tx_id` exists.
pub fn has_transaction(env: &Env, tx_id: &Symbol) -> bool {
    env.storage()
        .persistent()
        .has(&DataKey::Transaction(tx_id.clone()))
}

/// Shared transition helper (issue #57).
///
/// Validates that the transaction identified by `tx_id` exists and that its
/// current status is one of `valid_sources`, then writes the new `target`
/// status along with the `caller` and optional `reason`.
///
/// This is the single entry point used by every status transition so that
/// terminal-state guards and persistence stay consistent across the contract.
///
/// # Errors
/// Returns `Err(TransitionError::NotFound)` if the transaction does not exist,
/// or `Err(TransitionError::InvalidSource)` if the current status is not in
/// `valid_sources`.
pub fn transition_status(
    env: &Env,
    tx_id: &Symbol,
    valid_sources: &[TxStatus],
    target: TxStatus,
    caller: &Address,
    reason: Option<String>,
) -> Result<Transaction, TransitionError> {
    let mut tx = get_transaction(env, tx_id).ok_or(TransitionError::NotFound)?;

    if !valid_sources.contains(&tx.status) {
        return Err(TransitionError::InvalidSource);
    }

    tx.status = target;
    tx.caller = caller.clone();
    tx.reason = reason;
    set_transaction(env, &tx);

    Ok(tx)
}

/// Error returned by [`transition_status`].
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransitionError {
    NotFound,
    InvalidSource,
}

/// Marks a transaction as `Failed`.
///
/// `Failed` is reachable from any non-terminal state (`Pending` or
/// `Processing`) — unlike `Cancelled`, which is scoped to `Pending`/
/// `Processing` only. This asymmetry is documented and deliberate:
/// `fail_transaction` means "the anchor genuinely failed", while
/// `cancel_transaction` means "someone decided to stop this".
///
/// `reason` must satisfy issue #47's string-length cap
/// ([`MAX_REASON_LEN`]).
pub fn fail_transaction(
    env: &Env,
    tx_id: &Symbol,
    reason: String,
    caller: &Address,
) -> Result<Transaction, TransitionError> {
    // Enforce issue #47's string-length cap on the failure reason.
    if reason.len() > MAX_REASON_LEN {
        return Err(TransitionError::InvalidSource);
    }

    transition_status(
        env,
        tx_id,
        &[TxStatus::Pending, TxStatus::Processing],
        TxStatus::Failed,
        caller,
        Some(reason),
    )
}

/// Return the tags currently attached to a transaction.
///
/// Returns an empty vector when the transaction has no tags yet.
pub fn get_transaction_tags(env: &Env, tx_id: u64) -> Vec<String> {
    env.storage()
        .persistent()
        .get(&DataKey::TransactionTags(tx_id))
        .unwrap_or_else(|| Vec::new(env))
}

/// Append a tag, enforcing `MAX_TAGS_PER_TRANSACTION` (issue #471).
///
/// Returns `ContractError::NotFound` when the transaction does not exist. On
/// overflow this emits a `taglimit` event carrying the supplied count and the
/// limit, then returns `ContractError::TagLimitExceeded`.
pub fn add_transaction_tag(env: &Env, tx_id: u64, tag: String) -> Result<(), ContractError> {
    if !transaction_exists(env, tx_id) {
        return Err(ContractError::NotFound);
    }
    let tags = get_transaction_tags(env, tx_id);
    let supplied = tags.len();
    if supplied >= MAX_TAGS_PER_TRANSACTION {
        emit_tag_limit_exceeded(env, supplied + 1, MAX_TAGS_PER_TRANSACTION);
        return Err(ContractError::TagLimitExceeded);
    }
    let mut tags = tags;
    tags.push_back(tag);
    env.storage()
        .persistent()
        .set(&DataKey::TransactionTags(tx_id), &tags);
    Ok(())
}

/// Returns the effective relay approval threshold, applying the one-of-one
/// fallback.
///
/// Decision (issue #304): when the explicit N-of-M threshold was never
/// initialized, a single-signer-only contract is treated as an implicit
/// one-of-one set with threshold `1`. Once the explicit N-of-M storage is
/// written, the stored threshold is authoritative.
pub fn relay_threshold(env: &Env) -> u32 {
    if let Some(threshold) = get_relay_threshold(env) {
        return threshold;
    }
    if get_relay_signer(env).is_some() {
        1
    } else {
        0
    }
}

/// Returns the quorum threshold for relay-call approvals.
///
/// Defaults to `1` when no threshold has been configured via
/// `set_relay_threshold`, matching the single-relay-signer baseline where one
/// approval is sufficient.
pub fn get_relay_threshold(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::RelayThreshold)
        .unwrap_or(1)
}

/// Returns the set of signers that have approved `call_id` so far.
///
/// Approvals live in `temporary` storage per the README's storage-tier table
/// ("Relay approvals"), so they are cheap to write and are consumed once the
/// quorum threshold is met.
pub fn get_relay_approvals(env: &Env, call_id: u64) -> Vec<Address> {
    env.storage()
        .temporary()
        .get(&DataKey::RelayApprovals(call_id))
        .unwrap_or_else(|| Vec::new(env))
}

/// Records `caller`'s approval of `call_id` and reports whether quorum is met.
///
/// `caller` must be a member of the current relay-signer set; otherwise
/// [`Error::Unauthorized`] is returned. A signer approving the same `call_id`
/// twice does not double-count toward quorum: the duplicate is a no-op and the
/// current approval count is re-evaluated against the threshold.
///
/// Returns `true` exactly when the number of distinct approvals reaches the
/// threshold set via `set_relay_threshold` (exactly-at-threshold succeeds,
/// threshold-minus-one does not). When quorum is met the approval set is
/// consumed from `temporary` storage so the call cannot be replayed.
pub fn approve_relay_call(
    env: &Env,
    call_id: u64,
    caller: &Address,
) -> Result<bool, Error> {
    caller.require_auth();

    let signers = get_relay_signers(env);
    let mut is_signer = false;
    for signer in signers.iter() {
        if &signer == caller {
            is_signer = true;
            break;
        }
    }
    if !is_signer {
        return Err(Error::Unauthorized);
    }

    let mut approvals = get_relay_approvals(env, call_id);

    let mut already_approved = false;
    for approved in approvals.iter() {
        if &approved == caller {
            already_approved = true;
            break;
        }
    }
    if !already_approved {
        approvals.push_back(caller.clone());
    }

    let threshold = get_relay_threshold(env);
    let quorum_met = approvals.len() >= threshold;

    if quorum_met {
        // Consume the approval set once quorum is reached.
        env.storage()
            .temporary()
            .remove(&DataKey::RelayApprovals(call_id));
    } else {
        env.storage()
            .temporary()
            .set(&DataKey::RelayApprovals(call_id), &approvals);
    }

    Ok(quorum_met)
}

/// Returns the slot-based status index for `status` (issue #24).
///
/// The index is a `Vec<u64>` of transaction ids in insertion order, stored
/// under [`DataKey::StatusIndex`]. Reading it is O(1) in the number of
/// transactions; only the requested page is materialised.
fn get_status_index(env: &Env, status: &TransactionStatus) -> Vec<u64> {
    env.storage()
        .persistent()
        .get(&DataKey::StatusIndex(status.clone()))
        .unwrap_or_else(|| Vec::new(env))
}

/// Returns a page of transactions currently in `status`, unauthenticated.
///
/// Reads directly from the slot-based status index (issue #24) so the cost is
/// O(page-size) rather than O(total-transactions): only the `limit` ids in
/// `[offset, offset + limit)` are resolved to full [`Transaction`] records.
///
/// # Pagination and consistency
///
/// The index is append-ordered and each call re-reads the current index, so
/// the guaranteed consistency level is **eventually-consistent-per-ledger**:
/// within a single ledger the page is a consistent snapshot, but a transaction
/// that transitions out of `status` between two paginated calls may be absent
/// from (or shifted within) a later page. Callers that need a stable snapshot
/// across pages should pin to a ledger sequence and re-query on mismatch.
///
/// # Errors
///
/// Returns [`Error::InvalidLimit`] when `limit == 0` or
/// `limit > MAX_STATUS_PAGE_LIMIT`, per
/// `test_get_transactions_by_status_rejects_bad_limit`.
pub fn get_transactions_by_status(
    env: &Env,
    status: &TransactionStatus,
    offset: u32,
    limit: u32,
) -> Result<Vec<Transaction>, Error> {
    if limit == 0 || limit > MAX_STATUS_PAGE_LIMIT {
        return Err(Error::InvalidLimit);
    }

    let index = get_status_index(env, status);
    let total = index.len();

    let mut page = Vec::new(env);
    if offset >= total {
        return Ok(page);
    }

    let end = offset.saturating_add(limit).min(total);
    let mut i = offset;
    while i < end {
        let tx_id = index.get_unchecked(i);
        if let Some(tx) = env
            .storage()
            .persistent()
            .get::<DataKey, Transaction>(&DataKey::Transaction(tx_id))
        {
            // Skip entries that have transitioned out of `status` since the
            // index was last compacted; the index is eventually consistent.
            if tx.status == *status {
                page.push_back(tx);
            }
        }
        i += 1;
    }

    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{Address, Bytes, Env, String, Vec};

    #[test]
    fn round_trip_preserves_every_field() {
        let env = Env::default();
        let tx = Transaction {
            tx_id: Bytes::from_array(&env, &[1, 2, 3, 4]),
            status: TransactionStatus::Retrying,
            callback_type: CallbackType::OnFailure,
            amount: 1_000_000,
            stellar_account: Address::generate(&env),
            asset_code: String::from_str(&env, "USDC"),
            asset_issuer: Address::generate(&env),
            retry_count: 3,
            tags: Vec::new(&env),
        };

        let stored = pack(&tx);
        let restored = unpack(&stored);

        assert_eq!(restored, tx);
    }

    #[test]
    fn retry_count_defaults_to_zero_and_round_trips() {
        let env = Env::default();
        let tx = Transaction {
            tx_id: Bytes::from_array(&env, &[9, 9]),
            status: TransactionStatus::Pending,
            callback_type: CallbackType::None,
            amount: 0,
            stellar_account: Address::generate(&env),
            asset_code: String::from_str(&env, "XLM"),
            asset_issuer: Address::generate(&env),
            retry_count: 0,
            tags: Vec::new(&env),
        };

        let stored = pack(&tx);
        assert_eq!((stored.packed >> RETRY_SHIFT) & RETRY_MASK, 0);
        assert_eq!(unpack(&stored).retry_count, 0);
    }

    #[test]
    fn retry_count_is_masked_to_four_bits() {
        let env = Env::default();
        let tx = Transaction {
            tx_id: Bytes::from_array(&env, &[7]),
            status: TransactionStatus::Retrying,
            callback_type: CallbackType::OnComplete,
            amount: 5,
            stellar_account: Address::generate(&env),
            asset_code: String::from_str(&env, "USDC"),
            asset_issuer: Address::generate(&env),
            retry_count: 0xF,
            tags: Vec::new(&env),
        };

        let stored = pack(&tx);
        assert_eq!((stored.packed >> RETRY_SHIFT) & RETRY_MASK, 0xF);
        assert_eq!(unpack(&stored).retry_count, 0xF);
    }

    // ── TreasuryConfig::new validation (issue #451) ──────────────────────

    #[test]
    fn treasury_config_new_accepts_valid_config() {
        let env = Env::default();
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        let cfg = TreasuryConfig::new(a.clone(), b.clone(), 1_000)
            .expect("valid config should succeed");
        assert_eq!(cfg.party_a, a);
        assert_eq!(cfg.party_b, b);
        assert_eq!(cfg.epoch_cap, 1_000);
    }

    #[test]
    fn treasury_config_new_rejects_zero_epoch_cap() {
        let env = Env::default();
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        assert_eq!(
            TreasuryConfig::new(a, b, 0),
            Err(InvalidTreasuryConfig::EpochCapNotPositive),
        );
    }

    #[test]
    fn treasury_config_new_rejects_negative_epoch_cap() {
        let env = Env::default();
        let a = Address::generate(&env);
        let b = Address::generate(&env);
        assert_eq!(
            TreasuryConfig::new(a, b, -1),
            Err(InvalidTreasuryConfig::EpochCapNotPositive),
        );
    }

    #[test]
    fn treasury_config_new_rejects_identical_parties() {
        let env = Env::default();
        let a = Address::generate(&env);
        assert_eq!(
            TreasuryConfig::new(a.clone(), a, 1_000),
            Err(InvalidTreasuryConfig::PartiesNotDistinct),
        );
    }

    // ── PendingWithdrawal requester field (issue #452) ───────────────────

    #[test]
    fn pending_withdrawal_round_trips_requester_field() {
        let env = Env::default();
        let requester = Address::generate(&env);
        let proposer = Address::generate(&env);
        let destination = Address::generate(&env);
        let withdrawal = PendingWithdrawal {
            amount: 42_000,
            destination: destination.clone(),
            proposer: proposer.clone(),
            requester: requester.clone(),
        };
        set_pending_withdrawal(&env, 0, &withdrawal);
        let loaded = pending_withdrawal(&env, 0).expect("should be stored");
        assert_eq!(loaded.amount, 42_000);
        assert_eq!(loaded.destination, destination);
        assert_eq!(loaded.proposer, proposer);
        assert_eq!(loaded.requester, requester);
    }
}
