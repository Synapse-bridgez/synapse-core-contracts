//! Shared types, storage keys, and error codes for `synapse-core-contract`.
//!
//! All persistent state is keyed through [`StorageKey`] so that storage layout
//! changes are explicit and auditable. Error codes are stable `u32` values
//! exposed to callers via [`ContractError`].

use soroban_sdk::{contracterror, contracttype, Address, BytesN, String};

/// Storage keys used by the contract.
///
/// Every persistent entry is namespaced under one of these variants so that
/// upgrades can reason about the full storage surface.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageKey {
    /// Contract administrator address.
    Admin,
    /// Primary relay signer address.
    RelaySigner,
    /// Whether the contract has been initialised.
    Initialised,
    /// Schema version of the persisted state.
    SchemaVersion,
    /// Monotonic counter used to allocate transaction ids.
    TxCounter,
    /// A transaction record keyed by its id.
    Transaction(u64),
    /// Idempotency key -> transaction id mapping.
    IdempotencyKey(String),
    /// Registered callback endpoint for a transaction.
    Callback(u64),
    /// Pause flag.
    Paused,
    /// Relay signer set used for quorum-based upgrades.
    RelaySignerSet,
    /// Quorum threshold for the relay signer set.
    RelayThreshold,
}

/// Lifecycle status of a registered transaction.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum TransactionStatus {
    Pending = 0,
    Completed = 1,
    Failed = 2,
}

/// Type of callback being registered.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum CallbackType {
    Deposit = 0,
    Withdrawal = 1,
}

/// Payload submitted by the relay when registering a callback.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallbackPayload {
    pub transaction_id: String,
    pub stellar_account: String,
    pub amount: i128,
    pub asset_code: String,
    pub asset_issuer: String,
    pub idempotency_key: String,
    pub anchor_transaction_id: String,
    pub callback_type: CallbackType,
    pub callback_status: String,
}

/// Persisted transaction record.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transaction {
    pub id: u64,
    pub status: TransactionStatus,
    pub amount: i128,
    pub stellar_tx_hash: String,
    pub anchor_transaction_id: String,
}

/// Error codes returned by contract entry points.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ContractError {
    AlreadyInitialised = 1,
    NotInitialised = 2,
    Unauthorized = 3,
    InvalidAmount = 4,
    InvalidAsset = 5,
    InvalidAccount = 6,
    InvalidTransactionId = 7,
    InvalidIdempotencyKey = 8,
    InvalidCallbackStatus = 9,
    DuplicateRequest = 10,
    TransactionNotFound = 11,
    ContractPaused = 12,
    NotRelaySigner = 13,
    StorageError = 14,
    InvalidThreshold = 15,
    DuplicateRelaySigner = 16,
}
