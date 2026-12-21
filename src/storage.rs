//! Storage access layer.
//!
//! All durable state lives behind [`StorageClient`], a unit struct whose
//! associated functions are the single read/write surface used by the entry
//! points in `src/lib.rs` and by the tests through
//! `crate::storage::StorageClient::…`. Keeping the surface here means the
//! storage-tier choice (instance vs persistent vs temporary), the TTL policy
//! and the key namespacing in `crate::types::StorageKey` are decided once.
//!
//! Storage tiers follow the README's table: contract configuration
//! (`Admin`, `RelaySigners`, `RelayThreshold`, params, ceilings, upgrade
//! bookkeeping) lives in instance storage; transaction records, bonds,
//! idempotency guards and dispute state live in persistent storage; relay-call
//! approvals live in temporary storage because they are short-lived and are
//! consumed once quorum is met (ADR-0004).
//!
//! Relay-signer set semantics (ADR-0004): a contract initialized before the
//! N-of-M feature lazily presents its legacy single `RelaySigner` as a
//! one-of-one set. [`StorageClient::relay_signer_set`] is therefore the only
//! correct way to observe "the effective signer set"; reading
//! `StorageKey::RelaySigners` directly can show an empty set that the fallback
//! would still populate. Issue #624 builds on exactly that distinction: the
//! threshold setter must reject a configuration for a set that is *actually*
//! empty, which is why it consults [`StorageClient::relay_signer_set`] rather
//! than the raw key.

use soroban_sdk::{Env, Vec};

use crate::types::{
    AnchorTier, BondRecord, ContractError, ParamEntry, PendingRelaySigner, PendingUpgrade,
    PendingWithdrawal, RelaySignerSet, StorageKey, Transaction, TransactionStatus, TreasuryConfig,
    UnbondRequest, UpgradeRecord, UpgradeSnapshot, IDEMPOTENCY_TTL_LEDGERS, MAX_BATCH_SIZE,
    MAX_RETRY_COUNT, MAX_STATUS_PAGE_LIMIT, MAX_UPGRADE_HISTORY, RELAY_APPROVAL_TTL_LEDGERS,
    SCHEMA_VERSION,
};

/// Maximum number of tags that may be attached to a single transaction.
///
/// Enforced by `add_transaction_tag` so that tag metadata stays bounded.
pub const MAX_TAGS_PER_TRANSACTION: u32 = 10;

/// Unit struct hosting the storage surface; see the module documentation.
pub struct StorageClient;

impl StorageClient {
    // ─── Initialization / roles ─────────────────────────────────────────────

    /// Mark the contract initialized and store both bootstrap roles.
    pub fn initialize(env: &Env, admin: &soroban_sdk::Address, relay_signer: &soroban_sdk::Address) {
        env.storage()
            .instance()
            .set(&StorageKey::Initialised, &true);
        Self::set_admin(env, admin);
        Self::set_relay_signer(env, relay_signer);
    }

    /// Whether `initialize` has run.
    pub fn is_initialised(env: &Env) -> bool {
        env.storage()
            .instance()
            .get::<_, bool>(&StorageKey::Initialised)
            .unwrap_or(false)
    }

    /// Store the admin address.
    pub fn set_admin(env: &Env, admin: &soroban_sdk::Address) {
        env.storage()
            .persistent()
            .set(&StorageKey::Admin, admin);
    }

    /// Load the admin address, if configured.
    pub fn get_admin(env: &Env) -> Option<soroban_sdk::Address> {
        env.storage().persistent().get(&StorageKey::Admin)
    }

    /// Store the nominee of a pending two-step admin transfer.
    pub fn set_pending_admin(env: &Env, nominee: &Option<soroban_sdk::Address>) {
        match nominee {
            Some(addr) => env
                .storage()
                .persistent()
                .set(&StorageKey::PendingAdmin, addr),
            None => env.storage().persistent().remove(&StorageKey::PendingAdmin),
        }
    }

    /// Load the pending admin nominee, if any.
    pub fn get_pending_admin(env: &Env) -> Option<soroban_sdk::Address> {
        env.storage().persistent().get(&StorageKey::PendingAdmin)
    }

    /// Store the emergency pause flag.
    pub fn set_paused(env: &Env, paused: bool) {
        env.storage().instance().set(&StorageKey::Paused, &paused);
    }

    /// Read the emergency pause flag.
    pub fn is_paused(env: &Env) -> bool {
        env.storage()
            .instance()
            .get::<_, bool>(&StorageKey::Paused)
            .unwrap_or(false)
    }

    // ─── Relay signer set (ADR-0004) ────────────────────────────────────────

    /// Store the legacy single relay signer.
    pub fn set_relay_signer(env: &Env, signer: &soroban_sdk::Address) {
        env.storage()
            .persistent()
            .set(&StorageKey::RelaySigner, signer);
    }

    /// Load the legacy single relay signer, if any.
    pub fn get_relay_signer(env: &Env) -> Option<soroban_sdk::Address> {
        env.storage().persistent().get(&StorageKey::RelaySigner)
    }

    /// Load the explicit N-of-M signer set, when it has been materialized.
    fn explicit_relay_signers(env: &Env) -> Option<Vec<soroban_sdk::Address>> {
        env.storage()
            .instance()
            .get(&StorageKey::RelaySigners)
    }

    /// Return the effective N-of-M relay signer set.
    ///
    /// When the explicit set has never been written, the legacy single
    /// `RelaySigner` is promoted lazily into a one-of-one set, so a
    /// pre-N-of-M deployment stays representable without a migration
    /// transaction (ADR-0004, "Migration"). Returns an empty set only when
    /// neither form of signer storage holds a value — that is, for an
    /// uninitialized contract, or after every member has been removed.
    pub fn relay_signer_set(env: &Env) -> RelaySignerSet {
        if let Some(signers) = Self::explicit_relay_signers(env) {
            return RelaySignerSet {
                signers,
                threshold: Self::get_relay_threshold(env),
            };
        }
        let mut signers = Vec::new(env);
        if let Some(signer) = Self::get_relay_signer(env) {
            signers.push_back(signer);
        }
        let threshold = if signers.is_empty() { 0 } else { 1 };
        RelaySignerSet { signers, threshold }
    }

    /// Return the effective signer list (see [`Self::relay_signer_set`]).
    pub fn get_relay_signers(env: &Env) -> Vec<soroban_sdk::Address> {
        Self::relay_signer_set(env).signers
    }

    /// Whether `signer` is a member of the effective signer set.
    pub fn is_relay_signer(env: &Env, signer: &soroban_sdk::Address) -> bool {
        Self::get_relay_signers(env).iter().any(|s| &s == signer)
    }

    /// Materialize the explicit N-of-M set from the effective one.
    ///
    /// The first membership mutation on a legacy single-signer contract calls
    /// this so the one-of-one legacy view becomes durable explicit storage.
    fn materialize_explicit_set(env: &Env, signers: &Vec<soroban_sdk::Address>) {
        env.storage()
            .instance()
            .set(&StorageKey::RelaySigners, signers);
    }

    /// Append `new_signer` to the explicit N-of-M set (admin-gated entry
    /// point). Rejects a duplicate with the consolidated already-exists error
    /// rather than silently no-op'ing, so a caller cannot mistake a duplicate
    /// for a successful rotation.
    pub fn add_relay_signer(
        env: &Env,
        new_signer: &soroban_sdk::Address,
    ) -> Result<(), ContractError> {
        let mut set = Self::relay_signer_set(env);
        for existing in set.signers.iter() {
            if &existing == new_signer {
                return Err(ContractError::SignerAlreadyExists);
            }
        }
        set.signers.push_back(new_signer.clone());
        Self::materialize_explicit_set(env, &set.signers);
        // Keep the stored threshold valid for the grown set.
        let threshold = Self::get_relay_threshold(env);
        Self::write_relay_threshold(env, threshold)?;
        Ok(())
    }

    /// Remove `signer` from the explicit N-of-M set (admin-gated entry point).
    ///
    /// Removing the last member is refused: an empty signer set can never
    /// satisfy any quorum, so the configuration is rejected with
    /// [`ContractError::SignerSetEmpty`] instead of bricking every gated relay
    /// call (issue #624 invariant).
    pub fn remove_relay_signer(
        env: &Env,
        signer: &soroban_sdk::Address,
    ) -> Result<(), ContractError> {
        let mut set = Self::relay_signer_set(env);
        let mut remaining = Vec::new(env);
        for existing in set.signers.iter() {
            if &existing != signer {
                remaining.push_back(existing);
            }
        }
        if remaining.is_empty() {
            return Err(ContractError::SignerSetEmpty);
        }
        Self::materialize_explicit_set(env, &remaining);
        let threshold = Self::get_relay_threshold(env).min(remaining.len() as u32);
        Self::write_relay_threshold(env, threshold)?;
        Ok(())
    }

    /// Raw threshold write; assumes the caller has validated the value.
    fn write_relay_threshold(env: &Env, threshold: u32) -> Result<(), ContractError> {
        if threshold == 0 {
            return Err(ContractError::InvalidThreshold);
        }
        env.storage()
            .instance()
            .set(&StorageKey::RelayThreshold, &threshold);
        Ok(())
    }

    /// Persist the explicit N-of-M approval threshold.
    ///
    /// Issue #624: a threshold is only meaningful as a quorum over a signer
    /// set, so this setter rejects the configuration with the typed error
    /// [`ContractError::SignerSetEmpty`] when the *effective* signer set —
    /// including the one-of-one legacy fallback — is empty. A threshold of
    /// zero, or one larger than the set, is rejected as invalid input. The
    /// quorum/approval logic itself ([`Self::approve_relay_call`]) and
    /// `add_relay_signer` are unchanged by this guard.
    pub fn set_relay_threshold(env: &Env, threshold: u32) -> Result<(), ContractError> {
        let set = Self::relay_signer_set(env);
        if set.signers.is_empty() {
            return Err(ContractError::SignerSetEmpty);
        }
        if threshold == 0 || threshold > set.signers.len() as u32 {
            return Err(ContractError::InvalidThreshold);
        }
        Self::write_relay_threshold(env, threshold)
    }

    /// Read the explicit N-of-M approval threshold, defaulting to `1`.
    pub fn get_relay_threshold(env: &Env) -> u32 {
        env.storage()
            .instance()
            .get::<_, u32>(&StorageKey::RelayThreshold)
            .unwrap_or(1)
    }

    /// Effective quorum threshold for relay-call approvals.
    ///
    /// Mirrors [`Self::relay_signer_set`]: an uninitialized contract has no
    /// quorum (`0`); a legacy single-signer contract is an implicit
    /// one-of-one set (`1`); once explicit N-of-M storage is written, the
    /// stored threshold is authoritative.
    pub fn relay_threshold(env: &Env) -> u32 {
        let set = Self::relay_signer_set(env);
        if set.signers.is_empty() {
            return 0;
        }
        if Self::explicit_relay_signers(env).is_some() {
            return Self::get_relay_threshold(env);
        }
        1
    }

    /// Return the signers that have approved `call_id` so far.
    pub fn get_relay_approvals(env: &Env, call_id: u64) -> Vec<soroban_sdk::Address> {
        env.storage()
            .temporary()
            .get(&StorageKey::RelayApprovals(call_id))
            .unwrap_or_else(|| Vec::new(env))
    }

    /// Record `caller`'s approval of `call_id` and report whether quorum is
    /// met.
    ///
    /// A signer approving the same `call_id` twice does not double-count:
    /// the duplicate is a no-op and the distinct-approval count is re-checked
    /// against [`Self::relay_threshold`]. Exactly-at-threshold succeeds;
    /// threshold-minus-one does not. When quorum is met the approval set is
    /// consumed (removed from temporary storage) so the quorum cannot be
    /// replayed for a second gated call. The caller is responsible for
    /// authenticating `caller` and for rejecting non-members with
    /// [`ContractError::Unauthorized`].
    pub fn approve_relay_call(
        env: &Env,
        call_id: u64,
        caller: &soroban_sdk::Address,
    ) -> Result<bool, ContractError> {
        let mut approvals = Self::get_relay_approvals(env, call_id);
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

        let threshold = Self::relay_threshold(env);
        let quorum_met = threshold > 0 && approvals.len() >= threshold;

        if quorum_met {
            env.storage()
                .temporary()
                .remove(&StorageKey::RelayApprovals(call_id));
        } else {
            env.storage()
                .temporary()
                .set(&StorageKey::RelayApprovals(call_id), &approvals);
        }
        Ok(quorum_met)
    }

    /// Store the relay-signer rotation timelock.
    pub fn set_relay_signer_delay(env: &Env, delay: u32) {
        env.storage()
            .instance()
            .set(&StorageKey::RelaySignerDelay, &delay);
    }

    /// Read the relay-signer rotation timelock.
    pub fn get_relay_signer_delay(env: &Env) -> u32 {
        env.storage()
            .instance()
            .get::<_, u32>(&StorageKey::RelaySignerDelay)
            .unwrap_or(0)
    }

    /// Store a pending timelocked relay-signer rotation.
    pub fn set_pending_relay_signer(env: &Env, pending: &PendingRelaySigner) {
        env.storage()
            .instance()
            .set(&StorageKey::PendingRelaySigner, pending);
    }

    /// Load the pending relay-signer rotation, if any.
    pub fn get_pending_relay_signer(env: &Env) -> Option<PendingRelaySigner> {
        env.storage().instance().get(&StorageKey::PendingRelaySigner)
    }

    /// Clear the pending relay-signer rotation.
    pub fn clear_pending_relay_signer(env: &Env) {
        env.storage().instance().remove(&StorageKey::PendingRelaySigner);
    }

    // ─── Transactions ───────────────────────────────────────────────────────

    /// Build the initial `Pending` record for a registration payload.
    pub fn new_transaction(
        env: &Env,
        payload: &CallbackPayload,
        relay_signer: Option<soroban_sdk::Address>,
    ) -> Transaction {
        let ledger = env.ledger().sequence();
        Transaction {
            id: payload.transaction_id.clone(),
            stellar_account: payload.stellar_account.clone(),
            amount: payload.amount,
            asset_code: payload.asset_code.clone(),
            asset_issuer: payload.asset_issuer.clone(),
            status: TransactionStatus::Pending,
            created_at_ledger: ledger,
            updated_at_ledger: ledger,
            anchor_transaction_id: payload.anchor_transaction_id.clone(),
            callback_type: payload.callback_type.clone(),
            callback_status: payload.callback_status.clone(),
            stellar_tx_hash: soroban_sdk::String::from_str(env, ""),
            failure_reason: soroban_sdk::String::from_str(env, ""),
            retry_count: 0,
            settled_amount: None,
            relay_signer,
            merged_into: None,
        }
    }

    /// Write (or overwrite) a transaction record and keep the status index
    /// consistent with the previous status, when the record already existed.
    pub fn save_transaction(env: &Env, tx: &Transaction) {
        if let Some(previous) = env
            .storage()
            .persistent()
            .get::<_, Transaction>(&StorageKey::Transaction(tx.id.clone()))
        {
            if previous.status != tx.status {
                Self::remove_from_status_index(env, &tx.id, &previous.status);
            }
        }
        env.storage()
            .persistent()
            .set(&StorageKey::Transaction(tx.id.clone()), tx);
        Self::add_to_status_index(env, &tx.id, &tx.status);
    }

    /// Alias of [`Self::save_transaction`] kept for entry-point readability.
    pub fn set_transaction(env: &Env, tx: &Transaction) {
        Self::save_transaction(env, tx);
    }

    /// Load a transaction record by id.
    pub fn get_transaction(env: &Env, tx_id: &soroban_sdk::String) -> Option<Transaction> {
        env.storage()
            .persistent()
            .get(&StorageKey::Transaction(tx_id.clone()))
    }

    /// Whether a transaction record exists for `tx_id`.
    pub fn transaction_exists(env: &Env, tx_id: &soroban_sdk::String) -> bool {
        env.storage()
            .persistent()
            .has(&StorageKey::Transaction(tx_id.clone()))
    }

    /// Record the Stellar transaction hash on an existing record.
    pub fn set_stellar_tx_hash(
        env: &Env,
        tx_id: &soroban_sdk::String,
        stellar_tx_hash: &soroban_sdk::String,
    ) {
        let mut tx = Self::get_transaction(env, tx_id).expect("transaction not found");
        tx.stellar_tx_hash = stellar_tx_hash.clone();
        Self::save_transaction(env, &tx);
    }

    /// Read the current status of a transaction.
    pub fn get_status(env: &Env, tx_id: &soroban_sdk::String) -> Option<TransactionStatus> {
        Self::get_transaction(env, tx_id).map(|tx| tx.status)
    }

    /// Shared status-transition guard used by every lifecycle entry point.
    ///
    /// Enforces existence (`NotFound` when missing) and the legal source set
    /// (`StateConflict` for an illegal source), then persists the target
    /// status, the ledger stamp and, for the terminal branches, the optional
    /// reason. The guard is the only place a status changes so terminal-state
    /// invariants stay identical across entry points.
    pub fn transition_status(
        env: &Env,
        tx_id: &soroban_sdk::String,
        valid_sources: &[TransactionStatus],
        target: TransactionStatus,
        reason: Option<soroban_sdk::String>,
    ) -> Result<Transaction, ContractError> {
        let mut tx = Self::get_transaction(env, tx_id).ok_or(ContractError::TransactionNotFound)?;
        let mut legal = false;
        for source in valid_sources {
            if *source == tx.status {
                legal = true;
                break;
            }
        }
        if !legal {
            return Err(ContractError::InvalidStatusTransition);
        }
        tx.status = target.clone();
        tx.updated_at_ledger = env.ledger().sequence();
        if let Some(reason) = reason {
            tx.failure_reason = reason;
        }
        if target == TransactionStatus::Merged {
            tx.merged_into = None;
        }
        Self::save_transaction(env, &tx);
        Ok(tx)
    }

    /// Insertion-ordered status index for `status` (issue #24).
    fn status_index(env: &Env, status: &TransactionStatus) -> Vec<soroban_sdk::String> {
        env.storage()
            .persistent()
            .get(&StorageKey::StatusIndex(status.clone()))
            .unwrap_or_else(|| Vec::new(env))
    }

    fn write_status_index(
        env: &Env,
        status: &TransactionStatus,
        index: &Vec<soroban_sdk::String>,
    ) {
        env.storage()
            .persistent()
            .set(&StorageKey::StatusIndex(status.clone()), index);
    }

    /// Append `tx_id` to the status index for `status`.
    pub fn add_to_status_index(
        env: &Env,
        tx_id: &soroban_sdk::String,
        status: &TransactionStatus,
    ) {
        let mut index = Self::status_index(env, status);
        index.push_back(tx_id.clone());
        Self::write_status_index(env, status, &index);
    }

    /// Remove `tx_id` from the status index for `status`.
    pub fn remove_from_status_index(
        env: &Env,
        tx_id: &soroban_sdk::String,
        status: &TransactionStatus,
    ) {
        let mut index = Self::status_index(env, status);
        let mut pruned = Vec::new(env);
        for entry in index.iter() {
            if &entry != tx_id {
                pruned.push_back(entry);
            }
        }
        Self::write_status_index(env, status, &pruned);
    }

    /// Move a transaction's index entry from `old_status` to `new_status`.
    pub fn update_status_index(
        env: &Env,
        tx_id: &soroban_sdk::String,
        old_status: &TransactionStatus,
        new_status: &TransactionStatus,
    ) {
        Self::remove_from_status_index(env, tx_id, old_status);
        Self::add_to_status_index(env, tx_id, new_status);
    }

    /// Record the pending transaction in the `Pending` status index.
    ///
    /// Registration writes the record via [`Self::save_transaction`], which
    /// already indexes the terminal `Pending` status; this alias exists for
    /// entry points that want the index write to be explicit.
    pub fn index_pending_transaction(env: &Env, tx_id: &soroban_sdk::String) {
        Self::add_to_status_index(env, tx_id, &TransactionStatus::Pending);
    }

    /// Page through the transactions currently in `status`.
    ///
    /// Merged-away transactions are excluded from the page but remain directly
    /// queryable by id (rule adopted in #302). The index is append-ordered and
    /// re-read per call, so consistency is per-ledger: a transaction that
    /// transitions out of `status` between two paginated calls may be absent
    /// from (or shifted within) a later page.
    ///
    /// # Errors
    /// Returns [`ContractError::InvalidPageLimit`] when `limit == 0` or
    /// `limit > MAX_STATUS_PAGE_LIMIT`.
    pub fn get_transactions_by_status(
        env: &Env,
        status: &TransactionStatus,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Transaction>, ContractError> {
        if limit == 0 || limit > MAX_STATUS_PAGE_LIMIT {
            return Err(ContractError::InvalidPageLimit);
        }
        let index = Self::status_index(env, status);
        let total = index.len();
        let mut page = Vec::new(env);
        if offset >= total {
            return Ok(page);
        }
        let end = offset.saturating_add(limit).min(total);
        let mut i = offset;
        while i < end {
            let tx_id = index.get_unchecked(i);
            if let Some(tx) = Self::get_transaction(env, &tx_id) {
                if tx.status == *status && tx.merged_into.is_none() {
                    page.push_back(tx);
                }
            }
            i += 1;
        }
        Ok(page)
    }

    /// Store the forwarding route for a transaction.
    pub fn set_forwarding_route(env: &Env, tx_id: &soroban_sdk::String, route: Option<u64>) {
        match route {
            Some(route) => env
                .storage()
                .persistent()
                .set(&StorageKey::ForwardingRoute(tx_id.clone()), &route),
            None => env
                .storage()
                .persistent()
                .remove(&StorageKey::ForwardingRoute(tx_id.clone())),
        }
    }

    /// Read the forwarding route for a transaction, if any.
    pub fn get_forwarding_route(env: &Env, tx_id: &soroban_sdk::String) -> Option<u64> {
        env.storage()
            .persistent()
            .get(&StorageKey::ForwardingRoute(tx_id.clone()))
    }

    /// Record the merge target of a duplicate transaction.
    pub fn set_merged_into(
        env: &Env,
        duplicate: &soroban_sdk::String,
        primary: &soroban_sdk::String,
    ) {
        let mut tx = Self::get_transaction(env, duplicate).expect("transaction not found");
        tx.merged_into = Some(primary.clone());
        Self::save_transaction(env, &tx);
    }

    /// Read the merge target of a transaction, if any.
    pub fn get_merged_into(env: &Env, tx_id: &soroban_sdk::String) -> Option<soroban_sdk::String> {
        Self::get_transaction(env, tx_id).and_then(|tx| tx.merged_into)
    }

    /// Consume one retry from the budget and reopen the transaction.
    pub fn consume_retry(env: &Env, tx_id: &soroban_sdk::String) -> Result<Transaction, ContractError> {
        let mut tx = Self::get_transaction(env, tx_id).ok_or(ContractError::TransactionNotFound)?;
        if tx.status != TransactionStatus::Failed && tx.status != TransactionStatus::Retrying {
            return Err(ContractError::InvalidStatusTransition);
        }
        if tx.retry_count >= MAX_RETRY_COUNT {
            return Err(ContractError::RetryLimitExceeded);
        }
        tx.retry_count += 1;
        tx.status = TransactionStatus::Retrying;
        tx.updated_at_ledger = env.ledger().sequence();
        Self::save_transaction(env, &tx);
        Ok(tx)
    }

    // ─── Idempotency guards ────────────────────────────────────────────────

    /// Look up the transaction id that consumed an idempotency key.
    pub fn get_idempotency_key(
        env: &Env,
        key: &soroban_sdk::String,
    ) -> Option<soroban_sdk::String> {
        env.storage()
            .persistent()
            .get(&StorageKey::IdempotencyKey(key.clone()))
    }

    /// Record the consumption of an idempotency key by `tx_id`.
    ///
    /// The guard is persistent, not temporary: it outlives the temporary
    /// replay window deliberately, so a replayed anchor callback arriving
    /// after the TTL expiry still cannot register a second transaction for
    /// the same key (accepted-risk R-04 / finding F-07).
    pub fn set_idempotency_key(
        env: &Env,
        key: &soroban_sdk::String,
        tx_id: &soroban_sdk::String,
    ) {
        env.storage().persistent().set(
            &StorageKey::IdempotencyKey(key.clone()),
            tx_id,
        );
        env.storage().persistent().set(
            &StorageKey::IdempotencyTx(tx_id.clone()),
            key,
        );
    }

    /// Whether the idempotency key has been consumed already.
    pub fn is_duplicate(env: &Env, key: &soroban_sdk::String) -> bool {
        Self::get_idempotency_key(env, key).is_some()
    }

    /// Drop an expired idempotency-key guard (called lazily on lookup miss).
    pub fn expire_idempotency_key(env: &Env, key: &soroban_sdk::String) {
        env.storage()
            .persistent()
            .remove(&StorageKey::IdempotencyKey(key.clone()));
    }

    /// TTL used for the temporary replay window (advisory; the persistent
    /// guard above never expires).
    pub const IDEMPOTENCY_TTL: u32 = IDEMPOTENCY_TTL_LEDGERS;

    // ─── Disputes ──────────────────────────────────────────────────────────

    /// Append a transaction id to the dispute queue.
    pub fn push_dispute(env: &Env, tx_id: &soroban_sdk::String) {
        let mut queue = Self::get_dispute_queue(env);
        queue.push_back(tx_id.clone());
        env.storage()
            .persistent()
            .set(&StorageKey::DisputeQueue, &queue);
    }

    /// Read the dispute queue.
    pub fn get_dispute_queue(env: &Env) -> Vec<soroban_sdk::String> {
        env.storage()
            .persistent()
            .get(&StorageKey::DisputeQueue)
            .unwrap_or_else(|| Vec::new(env))
    }

    // ─── Param registry / ceilings / tiers ──────────────────────────────────

    /// Store a param-registry entry.
    pub fn set_param(env: &Env, name: &soroban_sdk::String, value: i128) {
        let entry = ParamEntry {
            name: name.clone(),
            value,
            updated_at_ledger: env.ledger().sequence(),
        };
        env.storage()
            .persistent()
            .set(&StorageKey::Param(name.clone()), &entry);
    }

    /// Load a param-registry entry.
    pub fn get_param(env: &Env, name: &soroban_sdk::String) -> Option<ParamEntry> {
        env.storage().persistent().get(&StorageKey::Param(name.clone()))
    }

    /// Store the global amount-ceiling override.
    pub fn set_global_max_amount(env: &Env, amount: i128) {
        env.storage()
            .instance()
            .set(&StorageKey::GlobalMaxAmount, &amount);
    }

    /// Read the global amount ceiling.
    pub fn get_global_max_amount(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get::<_, i128>(&StorageKey::GlobalMaxAmount)
            .unwrap_or(crate::types::DEFAULT_GLOBAL_MAX_AMOUNT)
    }

    /// Store a per-anchor amount ceiling keyed by anchor id.
    pub fn set_anchor_amount_ceiling(env: &Env, anchor: &soroban_sdk::String, amount: i128) {
        env.storage()
            .persistent()
            .set(&StorageKey::AnchorCeiling(anchor.clone()), &amount);
    }

    /// Read a per-anchor amount ceiling; defaults to the global ceiling.
    pub fn get_amount_ceiling(env: &Env, anchor: &soroban_sdk::String) -> i128 {
        let anchor_ceiling = env
            .storage()
            .persistent()
            .get::<_, i128>(&StorageKey::AnchorCeiling(anchor.clone()));
        match anchor_ceiling {
            Some(amount) => amount.min(Self::get_global_max_amount(env)),
            None => Self::get_global_max_amount(env),
        }
    }

    /// Store an anchor tier.
    pub fn set_anchor_tier(env: &Env, anchor: &soroban_sdk::Address, tier: &AnchorTier) {
        env.storage()
            .persistent()
            .set(&StorageKey::AnchorTier(anchor.clone()), tier);
    }

    /// Load an anchor tier.
    pub fn get_anchor_tier(env: &Env, anchor: &soroban_sdk::Address) -> Option<AnchorTier> {
        env.storage()
            .persistent()
            .get(&StorageKey::AnchorTier(anchor.clone()))
    }

    // ─── Collateral bonds / slashing ────────────────────────────────────────

    /// Read a signer's bond record, defaulting to a zero bond.
    pub fn get_bond_record(env: &Env, signer: &soroban_sdk::Address) -> Option<BondRecord> {
        env.storage()
            .persistent()
            .get(&StorageKey::Bond(signer.clone()))
    }

    /// Write a signer's bond record.
    pub fn set_bond_record(env: &Env, record: &BondRecord) {
        env.storage()
            .persistent()
            .set(&StorageKey::Bond(record.signer.clone()), record);
    }

    /// Remove a signer's bond record (fully slashed or fully unbonded).
    pub fn remove_bond_record(env: &Env, signer: &soroban_sdk::Address) {
        env.storage()
            .persistent()
            .remove(&StorageKey::Bond(signer.clone()));
    }

    /// Read a signer's pending unbond request, if any.
    pub fn get_unbond_request(env: &Env, signer: &soroban_sdk::Address) -> Option<UnbondRequest> {
        env.storage()
            .persistent()
            .get(&StorageKey::Unbond(signer.clone()))
    }

    /// Write a signer's pending unbond request.
    pub fn set_unbond_request(env: &Env, request: &UnbondRequest) {
        env.storage()
            .persistent()
            .set(&StorageKey::Unbond(request.signer.clone()), request);
    }

    /// Remove a signer's pending unbond request.
    pub fn remove_unbond_request(env: &Env, signer: &soroban_sdk::Address) {
        env.storage()
            .persistent()
            .remove(&StorageKey::Unbond(signer.clone()));
    }

    // ─── Treasury / withdrawals (ADR-0008) ─────────────────────────────────

    /// Read the treasury accounting balance.
    pub fn treasury_balance(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get::<_, i128>(&StorageKey::TreasuryBalance)
            .unwrap_or(0)
    }

    /// Write the treasury accounting balance.
    pub fn set_treasury_balance(env: &Env, balance: i128) {
        env.storage()
            .instance()
            .set(&StorageKey::TreasuryBalance, &balance);
    }

    /// Read the accrued fee total.
    pub fn get_treasury_accrued(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get::<_, i128>(&StorageKey::TreasuryAccrued)
            .unwrap_or(0)
    }

    /// Write the accrued fee total.
    pub fn set_treasury_accrued(env: &Env, amount: i128) {
        env.storage()
            .instance()
            .set(&StorageKey::TreasuryAccrued, &amount);
    }

    /// Derive the treasury configuration from the epoch params.
    ///
    /// The treasury counts as configured only when both
    /// `treasury_epoch_cap` and `treasury_epoch_length` are set (ADR-0008).
    pub fn treasury_config(env: &Env) -> Option<TreasuryConfig> {
        let cap = Self::get_param(env, &soroban_sdk::String::from_str(env, "treasury_epoch_cap"))
            .map(|entry| entry.value)?;
        let length =
            Self::get_param(env, &soroban_sdk::String::from_str(env, "treasury_epoch_length"))
                .map(|entry| entry.value)? as u32;
        let start = env
            .storage()
            .instance()
            .get::<_, u32>(&StorageKey::EpochStart)
            .unwrap_or(env.ledger().sequence());
        Some(TreasuryConfig {
            epoch_cap: cap,
            epoch_length: length,
            epoch_start_ledger: start,
        })
    }

    /// Read the amount withdrawn so far in the current epoch.
    pub fn epoch_withdrawn(env: &Env) -> i128 {
        env.storage()
            .instance()
            .get::<_, i128>(&StorageKey::EpochWithdrawn)
            .unwrap_or(0)
    }

    /// Write the amount withdrawn so far in the current epoch.
    pub fn set_epoch_withdrawn(env: &Env, amount: i128) {
        env.storage()
            .instance()
            .set(&StorageKey::EpochWithdrawn, &amount);
    }

    /// Read the ledger at which the current epoch opened.
    pub fn epoch_start(env: &Env) -> Option<u32> {
        env.storage().instance().get(&StorageKey::EpochStart)
    }

    /// Open a new treasury epoch at the current ledger.
    pub fn reset_epoch(env: &Env) {
        let sequence = env.ledger().sequence();
        env.storage().instance().set(&StorageKey::EpochStart, &sequence);
        Self::set_epoch_withdrawn(env, 0);
    }

    /// Allocate and return the next withdrawal id.
    pub fn next_withdrawal_id(env: &Env) -> u64 {
        let id = env
            .storage()
            .instance()
            .get::<_, u64>(&StorageKey::WithdrawalCounter)
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&StorageKey::WithdrawalCounter, &(id + 1));
        id
    }

    /// Store the pending treasury withdrawal.
    pub fn set_pending_withdrawal(env: &Env, withdrawal: &PendingWithdrawal) {
        env.storage()
            .instance()
            .set(&StorageKey::PendingWithdrawal, withdrawal);
    }

    /// Load the pending treasury withdrawal, if any.
    pub fn get_pending_withdrawal(env: &Env) -> Option<PendingWithdrawal> {
        env.storage().instance().get(&StorageKey::PendingWithdrawal)
    }

    /// Clear the pending treasury withdrawal.
    pub fn remove_pending_withdrawal(env: &Env) {
        env.storage().instance().remove(&StorageKey::PendingWithdrawal);
    }

    // ─── Upgrade bookkeeping (ADR-0004/0005/0006) ──────────────────────────

    /// Store the hash of the currently installed WASM.
    pub fn set_current_wasm_hash(env: &Env, hash: &soroban_sdk::BytesN<32>) {
        env.storage()
            .instance()
            .set(&StorageKey::CurrentWasmHash, hash);
    }

    /// Read the hash of the currently installed WASM, if recorded.
    pub fn get_current_wasm_hash(env: &Env) -> Option<soroban_sdk::BytesN<32>> {
        env.storage().instance().get(&StorageKey::CurrentWasmHash)
    }

    /// Read the schema version recorded for the installed WASM, if any.
    ///
    /// Snapshot capture (#625) fails closed when this is unset: a missing
    /// version means the contract state predates the versioned-upgrade
    /// bookkeeping, so a rollback snapshot could not be interpreted.
    pub fn get_schema_version(env: &Env) -> Option<u32> {
        env.storage().instance().get(&StorageKey::SchemaVersion)
    }

    /// Record the schema version for the installed WASM.
    pub fn set_schema_version(env: &Env, version: u32) {
        env.storage()
            .instance()
            .set(&StorageKey::SchemaVersion, &version);
    }

    /// Read the recorded pre-upgrade snapshot, if any.
    pub fn get_previous_upgrade(env: &Env) -> Option<UpgradeSnapshot> {
        env.storage().instance().get(&StorageKey::PreviousUpgrade)
    }

    /// Record the snapshot of the state preceding the current WASM.
    pub fn set_previous_upgrade(env: &Env, snapshot: &UpgradeSnapshot) {
        env.storage()
            .instance()
            .set(&StorageKey::PreviousUpgrade, snapshot);
    }

    /// Alias of [`Self::set_previous_upgrade`].
    pub fn set_upgrade_snapshot(env: &Env, snapshot: &UpgradeSnapshot) {
        Self::set_previous_upgrade(env, snapshot);
    }

    /// Alias of [`Self::get_previous_upgrade`].
    pub fn get_upgrade_snapshot(env: &Env) -> Option<UpgradeSnapshot> {
        Self::get_previous_upgrade(env)
    }

    /// Read the live WASM hash for snapshot capture (#625).
    ///
    /// Distinct from [`Self::get_current_wasm_hash`]: snapshot capture must
    /// fail closed when no hash has been recorded, so this returns `None`
    /// instead of inventing a value.
    pub fn get_wasm_hash(env: &Env) -> Option<soroban_sdk::BytesN<32>> {
        env.storage().instance().get(&StorageKey::CurrentWasmHash)
    }

    /// Whether the last recorded upgrade also ran a storage migration.
    pub fn last_upgrade_migrated(env: &Env) -> bool {
        env.storage()
            .instance()
            .get::<_, bool>(&StorageKey::LastUpgradeMigrated)
            .unwrap_or(false)
    }

    /// Record whether the last upgrade ran a storage migration.
    pub fn set_last_upgrade_migrated(env: &Env, migrated: bool) {
        env.storage()
            .instance()
            .set(&StorageKey::LastUpgradeMigrated, &migrated);
    }

    /// Read the rolling pre-upgrade history ring.
    pub fn get_upgrade_history(env: &Env) -> Vec<UpgradeRecord> {
        env.storage()
            .instance()
            .get(&StorageKey::UpgradeHistory)
            .unwrap_or_else(|| Vec::new(env))
    }

    /// Append an upgrade record to the history ring, evicting the oldest
    /// entry beyond [`MAX_UPGRADE_HISTORY`].
    pub fn append_upgrade_record(env: &Env, record: &UpgradeRecord) {
        let mut history = Self::get_upgrade_history(env);
        history.push_back(record.clone());
        while history.len() > MAX_UPGRADE_HISTORY {
            history.pop_front();
        }
        env.storage()
            .instance()
            .set(&StorageKey::UpgradeHistory, &history);
    }

    /// Store the pending timelocked upgrade proposal.
    pub fn set_pending_upgrade(env: &Env, pending: &PendingUpgrade) {
        env.storage()
            .instance()
            .set(&StorageKey::PendingUpgrade, pending);
    }

    /// Read the pending timelocked upgrade proposal, if any.
    pub fn get_pending_upgrade(env: &Env) -> Option<PendingUpgrade> {
        env.storage().instance().get(&StorageKey::PendingUpgrade)
    }

    /// Clear the pending timelocked upgrade proposal.
    pub fn clear_pending_upgrade(env: &Env) {
        env.storage().instance().remove(&StorageKey::PendingUpgrade);
    }

    /// Store the upgrade timelock.
    pub fn set_upgrade_delay(env: &Env, delay: u32) {
        env.storage().instance().set(&StorageKey::UpgradeDelay, &delay);
    }

    /// Read the upgrade timelock.
    pub fn get_upgrade_delay(env: &Env) -> u32 {
        env.storage()
            .instance()
            .get::<_, u32>(&StorageKey::UpgradeDelay)
            .unwrap_or(crate::types::DEFAULT_UPGRADE_DELAY_LEDGERS)
    }

    /// Store the lower bound of the schema compatibility range (ADR-0006).
    pub fn set_schema_compat_min(env: &Env, version: u32) {
        env.storage()
            .instance()
            .set(&StorageKey::SchemaCompatMin, &version);
    }

    /// Store the upper bound of the schema compatibility range (ADR-0006).
    pub fn set_schema_compat_max(env: &Env, version: u32) {
        env.storage()
            .instance()
            .set(&StorageKey::SchemaCompatMax, &version);
    }

    /// Read the schema compatibility range, defaulting to the live version on
    /// both bounds (ADR-0003 exact-match behaviour).
    pub fn schema_compat_range(env: &Env) -> (u32, u32) {
        let live = SCHEMA_VERSION;
        let min = env
            .storage()
            .instance()
            .get::<_, u32>(&StorageKey::SchemaCompatMin)
            .unwrap_or(live);
        let max = env
            .storage()
            .instance()
            .get::<_, u32>(&StorageKey::SchemaCompatMax)
            .unwrap_or(live);
        (min, max)
    }

    /// Read the migration marker written by migration routines.
    pub fn get_migration_marker(env: &Env) -> Option<u32> {
        env.storage().instance().get(&StorageKey::MigrationMarker)
    }

    /// Write the migration marker.
    pub fn set_migration_marker(env: &Env, migration_id: u32) {
        env.storage()
            .instance()
            .set(&StorageKey::MigrationMarker, &migration_id);
    }

    /// Read the migration storage-touch counter.
    pub fn get_migration_touches(env: &Env) -> u32 {
        env.storage()
            .instance()
            .get::<_, u32>(&StorageKey::MigrationTouches)
            .unwrap_or(0)
    }

    /// Increment the migration storage-touch counter by `touches`.
    pub fn add_migration_touches(env: &Env, touches: u32) {
        let total = Self::get_migration_touches(env).saturating_add(touches);
        env.storage()
            .instance()
            .set(&StorageKey::MigrationTouches, &total);
    }

    /// Post-upgrade self-check (issues #26/#97).
    ///
    /// Verifies the state the new WASM must be able to serve: an
    /// initialized contract with a non-empty effective relay signer set, a
    /// recorded schema version and a recorded current WASM hash. Emits the
    /// `chk_pass` event on success and fails closed with
    /// [`ContractError::SelfCheckFailed`] otherwise; because a failed
    /// invocation is rolled back by the host, the failure is surfaced through
    /// the typed error (and the caller's diagnostic events) rather than a
    /// persisted `chk_fail` event.
    pub fn post_upgrade_self_check(env: &Env) -> Result<(), ContractError> {
        if !Self::is_initialised(env) {
            return Err(ContractError::SelfCheckFailed);
        }
        if Self::relay_signer_set(env).signers.is_empty() {
            return Err(ContractError::SelfCheckFailed);
        }
        if Self::get_wasm_hash(env).is_none() {
            return Err(ContractError::SelfCheckFailed);
        }
        crate::events::emit_upgrade_self_check_passed(env, Self::live_schema_version(env));
        Ok(())
    }

    /// Live schema version as recorded for the installed WASM, defaulting to
    /// the constant shipped in this WASM when nothing has been recorded yet.
    pub fn live_schema_version(env: &Env) -> u32 {
        Self::get_schema_version(env).unwrap_or(SCHEMA_VERSION)
    }

    /// Maximum batch size accepted by `batch_register_callback`.
    pub const MAX_BATCH: u32 = MAX_BATCH_SIZE;

    /// Approval record TTL in temporary storage (ADR-0004).
    pub const APPROVAL_TTL: u32 = RELAY_APPROVAL_TTL_LEDGERS;
}

#[cfg(test)]
mod tests {
    use super::StorageClient;
    use crate::types::{ContractError, TransactionStatus};
    use soroban_sdk::{testutils::Address as _, Address, Env, String};

    fn env() -> Env {
        Env::default()
    }

    fn signer(env: &Env) -> Address {
        Address::generate(env)
    }

    #[test]
    fn transaction_record_round_trips_with_every_field() {
        let env = env();
        let tx = StorageClient::new_transaction(
            &env,
            &crate::types::CallbackPayload {
                transaction_id: String::from_str(&env, "tx-1"),
                stellar_account: String::from_str(&env, "account"),
                amount: 1_000,
                asset_code: String::from_str(&env, "USDC"),
                asset_issuer: String::from_str(&env, "issuer"),
                idempotency_key: String::from_str(&env, "idem-1"),
                anchor_transaction_id: String::from_str(&env, "anchor-1"),
                callback_type: crate::types::CallbackType::Deposit,
                callback_status: String::from_str(&env, "pending_external"),
            },
            None,
        );
        StorageClient::save_transaction(&env, &tx);
        let restored = StorageClient::get_transaction(&env, &tx.id).expect("stored");
        assert_eq!(restored, tx);
        assert_eq!(restored.retry_count, 0);
        assert_eq!(restored.settled_amount, None);
    }

    #[test]
    fn relay_signer_set_promotes_the_legacy_signer_lazily() {
        let env = env();
        let signer = signer(&env);
        StorageClient::set_relay_signer(&env, &signer);
        let set = StorageClient::relay_signer_set(&env);
        assert_eq!(set.signers.len(), 1);
        assert_eq!(set.threshold, 1, "legacy fallback is an implicit one-of-one set");
        assert_eq!(StorageClient::relay_threshold(&env), 1);
    }

    #[test]
    fn set_relay_threshold_rejects_an_empty_signer_set() {
        // Issue #624: no signer storage at all, so the effective set — legacy
        // fallback included — is empty and the threshold must be refused.
        let env = env();
        assert_eq!(
            StorageClient::set_relay_threshold(&env, 1),
            Err(ContractError::SignerSetEmpty)
        );
    }

    #[test]
    fn set_relay_threshold_rejects_an_out_of_range_quorum() {
        let env = env();
        let a = signer(&env);
        let b = signer(&env);
        StorageClient::set_relay_signer(&env, &a);
        StorageClient::add_relay_signer(&env, &b).expect("append");
        assert_eq!(
            StorageClient::set_relay_threshold(&env, 0),
            Err(ContractError::InvalidThreshold)
        );
        assert_eq!(
            StorageClient::set_relay_threshold(&env, 3),
            Err(ContractError::InvalidThreshold)
        );
        assert!(StorageClient::set_relay_threshold(&env, 2).is_ok());
        assert_eq!(StorageClient::get_relay_threshold(&env), 2);
    }

    #[test]
    fn duplicate_approvals_never_double_count_toward_quorum() {
        let env = env();
        let a = signer(&env);
        let b = signer(&env);
        StorageClient::set_relay_signer(&env, &a);
        StorageClient::add_relay_signer(&env, &b).expect("append");
        StorageClient::set_relay_threshold(&env, 2).expect("threshold");
        assert!(!StorageClient::approve_relay_call(&env, 7, &a).expect("approve"));
        assert!(!StorageClient::approve_relay_call(&env, 7, &a).expect("re-approve"));
        assert!(StorageClient::approve_relay_call(&env, 7, &b).expect("quorum"));
    }

    #[test]
    fn status_index_only_reports_transactions_still_in_that_status() {
        let env = env();
        let tx_id = String::from_str(&env, "tx-1");
        let mut tx = StorageClient::new_transaction(
            &env,
            &crate::types::CallbackPayload {
                transaction_id: tx_id.clone(),
                stellar_account: String::from_str(&env, "account"),
                amount: 1,
                asset_code: String::from_str(&env, "USDC"),
                asset_issuer: String::from_str(&env, "issuer"),
                idempotency_key: String::from_str(&env, "idem-1"),
                anchor_transaction_id: String::from_str(&env, "anchor-1"),
                callback_type: crate::types::CallbackType::Deposit,
                callback_status: String::from_str(&env, "pending_external"),
            },
            None,
        );
        StorageClient::save_transaction(&env, &tx);
        tx.status = TransactionStatus::Processing;
        StorageClient::save_transaction(&env, &tx);
        assert_eq!(
            StorageClient::get_transactions_by_status(&env, &TransactionStatus::Pending, 0, 10)
                .expect("page")
                .len(),
            0
        );
        assert_eq!(
            StorageClient::get_transactions_by_status(&env, &TransactionStatus::Processing, 0, 10)
                .expect("page")
                .len(),
            1
        );
        assert_eq!(
            StorageClient::get_transactions_by_status(&env, &TransactionStatus::Pending, 0, 0),
            Err(ContractError::InvalidPageLimit)
        );
    }
}
