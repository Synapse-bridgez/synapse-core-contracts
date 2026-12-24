// src/storage.rs - Issues #233, #235, #234, #236
// Restore StorageClient persistent/instance/temporary storage helpers

#![no_std]

use soroban_sdk::{Env, Address, Symbol, symbol_short, contracttype};

// ============================================================================
// Issue #233: Persistent Storage for Transaction Records
// ============================================================================

// ============================================================================
// Issue #233: Persistent Storage for Transaction Records
// ============================================================================

/// A transaction record persisted in the contract's persistent storage.
///
/// Every registered callback is stored as a `StoredTransaction` under the key
/// `(symbol_short!("tx"), tx_id)`. The contract is responsible for writing
/// this record on registration; callers supply the `transaction_id` and
/// `payload_hash`, while the contract derives `timestamp` and `expiry`.
///
/// ## Storage tier
///
/// `StoredTransaction` is written to **persistent** storage
/// (`env.storage().persistent()`), which survives across ledger boundaries and
/// is not subject to the automatic TTL-based eviction that applies to temporary
/// storage.  See `DECISIONS.md §4` for the storage-upgrade boundary guarantees
/// that this record must satisfy across contract upgrades.
///
/// ## Upgrade compatibility
///
/// Adding fields to this struct is a backward-compatible change (see
/// `DECISIONS.md §4 "When an upgrade is appropriate"`).  Removing or
/// reordering fields is a breaking schema change and requires a schema-version
/// bump in `migrations.toml`.
#[derive(Clone)]
#[contracttype]
pub struct StoredTransaction {
    /// The caller-supplied transaction identifier.
    ///
    /// A short, unique key chosen by the caller (the off-chain relay) at
    /// registration time.  Set by the **caller**; the contract does not
    /// generate or validate the content.
    ///
    /// Valid range: any `Symbol` representable in Soroban (up to 32 bytes of
    /// alphanumeric/underscore characters).
    pub transaction_id: Symbol,

    /// Lifecycle status of the transaction.
    ///
    /// Set by the **contract** on every status transition.  The valid values
    /// and their meanings are:
    ///
    /// | Value | Meaning |
    /// |-------|---------|
    /// | `0`   | `registered` — the callback was accepted and is awaiting processing. |
    /// | `1`   | `executed`   — the transaction has been processed successfully. |
    /// | `2`   | `failed`     — the transaction was attempted but could not complete. |
    /// | `3`   | `cancelled`  — the transaction was cancelled before execution. |
    ///
    /// Any value outside `0..=3` is invalid and must not be written.
    pub status: u32,

    /// Ledger sequence number at which the transaction was registered.
    ///
    /// Set by the **contract** to `env.ledger().sequence()` cast to `u64` at
    /// the time the record is first written.  Monotonically increasing within
    /// a single deployment.
    ///
    /// Unit: Soroban ledger sequence (dimensionless counter).  Valid range:
    /// `0..=u64::MAX`, though in practice bounded by the ledger sequence of
    /// the Stellar network at registration time.
    pub timestamp: u64,

    /// SHA-256 hash of the transaction payload as supplied by the caller.
    ///
    /// Set by the **caller** (the off-chain relay) at registration time.  Used
    /// by auditors to verify that the on-chain record matches the original
    /// off-chain payload without storing the full payload on-chain.
    ///
    /// Unit: raw bytes.  Valid range: exactly 32 bytes (a full SHA-256 output);
    /// the all-zeros value `[0u8; 32]` is a valid (but meaningless) hash and
    /// is not rejected.
    pub payload_hash: [u8; 32],

    /// Ledger sequence number after which `has_transaction` treats the record
    /// as expired.
    ///
    /// Set by the **caller** at registration time (the relay determines how
    /// long the registration should remain active).  When
    /// `env.ledger().sequence() as u64 > expiry`, `has_transaction` returns
    /// `false`, even though the record remains in persistent storage.
    ///
    /// Unit: Soroban ledger sequence (dimensionless counter).  Valid range:
    /// `timestamp..=u64::MAX`; an expiry earlier than `timestamp` causes
    /// `has_transaction` to return `false` immediately on the first check
    /// after registration, which is likely a caller bug.
    pub expiry: u64,
}

/// Persist a [`StoredTransaction`] record under its `tx_id` key.
///
/// Writes to **persistent** storage using the compound key
/// `(symbol_short!("tx"), tx_id)`.  Overwrites any previously stored record
/// for the same `tx_id` without error, so callers that need compare-and-swap
/// semantics must read first with [`get_transaction`].
pub fn store_transaction(env: &Env, tx_id: &Symbol, tx: &StoredTransaction) {
    let key = (symbol_short!("tx"), tx_id);
    env.storage().persistent().set(&key, tx);
}

/// Load the [`StoredTransaction`] for `tx_id`, or `None` if it has never been
/// stored.
///
/// Does **not** check the `expiry` field; callers that need expiry semantics
/// should use [`has_transaction`] instead.
pub fn get_transaction(env: &Env, tx_id: &Symbol) -> Option<StoredTransaction> {
    let key = (symbol_short!("tx"), tx_id);
    env.storage().persistent().get(&key)
}

/// Return `true` if a non-expired [`StoredTransaction`] exists for `tx_id`.
///
/// A transaction is considered non-expired when
/// `env.ledger().sequence() as u64 <= tx.expiry`.  Returns `false` when no
/// record exists for `tx_id` or when the record's `expiry` has passed.
///
/// Note that an expired record is **not** automatically removed from storage;
/// it remains in persistent storage until explicitly deleted.
pub fn has_transaction(env: &Env, tx_id: &Symbol) -> bool {
    match get_transaction(env, tx_id) {
        Some(tx) => env.ledger().sequence() as u64 <= tx.expiry,
        None => false,
    }
}// ============================================================================
// Issue #235: Instance Storage for Hot-Path Values
// ============================================================================

#[derive(Clone)]
#[contracttype]
pub struct ContractState {
    pub admin: Address,
    pub relay_signer: Address,
    pub paused: bool,
    pub default_ceiling: i128,
}

pub fn init_contract_state(env: &Env, state: &ContractState) {
    env.storage().instance().set(&symbol_short!("state"), state);
}

pub fn get_contract_state(env: &Env) -> Option<ContractState> {
    env.storage().instance().get(&symbol_short!("state"))
}

pub fn set_paused(env: &Env, paused: bool) {
    let mut state = get_contract_state(env).expect("state not initialized");
    state.paused = paused;
    env.storage().instance().set(&symbol_short!("state"), &state);
}

pub fn is_paused(env: &Env) -> bool {
    get_contract_state(env).map(|s| s.paused).unwrap_or(false)
}

pub fn get_default_ceiling(env: &Env) -> i128 {
    get_contract_state(env).map(|s| s.default_ceiling).unwrap_or(0)
}

pub fn get_relay_signer(env: &Env) -> Option<Address> {
    get_contract_state(env).map(|s| s.relay_signer)
}

pub fn get_admin(env: &Env) -> Option<Address> {
    get_contract_state(env).map(|s| s.admin)
}

// ============================================================================
// Issue #234: Temporary Storage for Idempotency Keys (24h TTL)
// ============================================================================

pub fn store_idempotency_key(env: &Env, key: &Symbol, tx_id: &Symbol) {
    let storage_key = (symbol_short!("idempot"), key);
    env.storage().temporary().set(&storage_key, tx_id);
}

pub fn get_idempotency_result(env: &Env, key: &Symbol) -> Option<Symbol> {
    let storage_key = (symbol_short!("idempot"), key);
    env.storage().temporary().get(&storage_key)
}

pub fn idempotency_key_exists(env: &Env, key: &Symbol) -> bool {
    get_idempotency_result(env, key).is_some()
}

// ============================================================================
// Issue #234: Durable Secondary Guard (Permanent Hard Guard)
// ============================================================================

pub fn store_transaction_durable(env: &Env, tx_id: &Symbol, timestamp: u64) {
    let key = (symbol_short!("txdurable"), tx_id);
    env.storage().persistent().set(&key, &timestamp);
}

pub fn has_transaction_durable(env: &Env, tx_id: &Symbol) -> bool {
    let key = (symbol_short!("txdurable"), tx_id);
    env.storage().persistent().has(&key)
}

// ============================================================================
// Issue #236: O(1) Slot-Based Status Index
// ============================================================================

#[derive(Clone)]
#[contracttype]
pub struct StatusSlot {
    pub slot_index: u32,
    pub transaction_ids: [Symbol; 1024],  // Fixed-size array for O(1) access
    pub count: u32,
}

pub fn get_status_index(env: &Env, status: u32) -> Option<StatusSlot> {
    let key = (symbol_short!("statidx"), status);
    env.storage().persistent().get(&key)
}

pub fn add_to_status_index(env: &Env, status: u32, tx_id: Symbol) {
    let key = (symbol_short!("statidx"), status);
    let mut index = env.storage().persistent().get(&key).unwrap_or(StatusSlot {
        slot_index: 0,
        transaction_ids: [symbol_short!(""); 1024],
        count: 0,
    });

    if index.count < 1024 {
        index.transaction_ids[index.count as usize] = tx_id;
        index.count += 1;
        env.storage().persistent().set(&key, &index);
    }
}

pub fn get_transactions_by_status(env: &Env, status: u32, offset: u32, limit: u32) -> Vec<Symbol> {
    let key = (symbol_short!("statidx"), status);
    let index = match env.storage().persistent().get(&key) {
        Some(idx) => idx,
        None => return soroban_sdk::vec![env],
    };

    let mut result = soroban_sdk::vec![env];
    let end = std::cmp::min(offset + limit, index.count);

    for i in offset..end {
        result.push_back(index.transaction_ids[i as usize].clone());
    }

    result
}

pub fn update_transaction_status(env: &Env, tx_id: &Symbol, old_status: u32, new_status: u32) {
    // Remove from old status index
    let old_key = (symbol_short!("statidx"), old_status);
    if let Some(mut index) = env.storage().persistent().get::<_, StatusSlot>(&old_key) {
        // Find and remove tx_id
        for i in 0..index.count as usize {
            if index.transaction_ids[i] == *tx_id {
                // Swap with last element
                index.transaction_ids[i] = index.transaction_ids[index.count as usize - 1];
                index.count -= 1;
                break;
            }
        }
        env.storage().persistent().set(&old_key, &index);
    }

    // Add to new status index
    add_to_status_index(env, new_status, tx_id.clone());
}
