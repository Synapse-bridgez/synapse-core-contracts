//! Shared types, constants, and the contract error enum.
//!
//! This module holds the minimal surface backing issues #469–#472: the
//! `ContractError` enum (with a distinct code per admin guard for #469, a
//! `ZeroAmount` code for #472, and a `TagLimitExceeded` code for #471 whose
//! supplied count/limit travel in an event), the storage keys, and the
//! `PauseState` snapshot returned by the `get_pause_state` query (#470).

use soroban_sdk::{contracterror, contracttype, String};

/// Maximum number of tags that may be attached to a single transaction.
//! Shared types, storage keys, and error codes for `synapse-core-contract`.
//!
//! All persistent state is keyed through [`StorageKey`] so that storage layout
//! changes are explicit and auditable. Error codes are stable `u32` values
//! exposed to callers via [`ContractError`].

use soroban_sdk::{contracterror, contracttype, Address, BytesN, String};

/// Maximum number of tags that may be attached to a single transaction.
///
/// Enforced by `validate_tags` in `src/validation.rs` and
/// `crate::storage::add_transaction_tag`. When the bound is exceeded the
/// contract emits a `taglimit` event carrying the supplied count and the
/// limit (issue #471).
///
/// # Rationale
///
/// Each tag is a `String` stored in the per-transaction tag list, so the
/// bound caps the worst-case storage and CPU cost of a tag write. The value
/// of 10 is chosen to stay within the resource budget documented in
/// `COST_MODEL.md` and `resource_baseline.toml`: it keeps the tag list small
/// enough that a single transaction's tag storage and the linear scan in
/// `validate_tags` remain well under the per-invocation CPU and memory
/// ceilings, while still allowing callers to attach a useful set of labels.
/// Raising this constant requires re-checking those budget numbers.
pub const MAX_TAGS_PER_TRANSACTION: u32 = 10;

/// Storage keys for the minimal contract state.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// The administrator address.
    Admin,
    /// The trusted off-chain relay signer.
    RelaySigner,
    /// The pending admin proposed via two-step transfer.
    PendingAdmin,
    /// The emergency guardian.
    Guardian,
    /// Whether the contract is paused.
    Paused,
    /// The optional pause reason.
    PauseReason,
    /// Whether the contract has been initialised.
    Initialised,
    /// The treasury balance available for withdrawal.
    ///
    /// Stored as a raw `i128` in stroops (1 whole token = 10^7 stroops), the
    /// same unit assumed by `validate_amount_ceiling` in `src/validation.rs`
    /// and documented in `COST_MODEL.md`. The intended range is
    /// `0..=i128::MAX`; non-negativity is not currently enforced by the
    /// storage setters, so callers must not assume it is checked.
    TreasuryBalance,
    /// A transaction record, keyed by id.
    Transaction(u64),
    /// The tags attached to a transaction, keyed by id.
    TransactionTags(u64),
}

/// Snapshot of the contract's pause state, returned by `get_pause_state`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PauseState {
    /// Whether the contract is currently paused.
    pub paused: bool,
    /// The reason recorded when pause was engaged, if any.
    pub reason: Option<String>,
}

/// A minimal on-chain transaction record.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transaction {
    /// The transaction identifier.
    pub id: u64,
    /// The transferred amount.
    pub amount: i128,
}

/// Contract error codes.
///
/// Every variant is a stable, documented code (see `docs/error-codes.md`).
/// The admin guards in `crate::admin` each return a distinct variant
/// (issue #469) so a caller can tell which precondition failed.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
/// Every persistent entry is namespaced under one of these variants so that
/// upgrades can reason about the full storage surface.
///
/// # Storage encoding
///
/// `PauseState` is persisted to contract storage via its `#[contracttype]`
/// derived encoding, which is part of the public surface: changing it would
/// break existing contract state. The stored form is a two-field map/struct
/// with the fields in declaration order:
///
/// 1. `paused: bool` — encoded as a single boolean value.
/// 2. `reason: Option<String>` — encoded as `None` (void) when absent, or
///    `Some(String)` when a reason was recorded.
///
/// Note that the encoding is positional (field order matters) and that the
/// `Option` is encoded as a tagged union rather than an empty string, so
/// `None` and `Some("")` are distinct stored values. The round-trip test in
/// `src/test_pause.rs` pins this exact encoding for every variant.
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
    /// A supplied amount was zero or non-positive (issue #472). Transfers and
    /// treasury withdrawals must carry a positive amount.
    ZeroAmount = 1,
    /// The amount exceeded the resolved ceiling.
    AmountExceedsCeiling = 2,
    /// More than `MAX_TAGS_PER_TRANSACTION` tags were supplied (issue #471).
    /// The supplied count and the limit are emitted in a `taglimit` event.
    TagLimitExceeded = 3,
    /// A tag contained a byte outside printable ASCII (0x20–0x7E), such as a
    /// non-ASCII character or a control character (issue #551).
    InvalidTagCharacter = 4,
    /// `require_admin` failed: caller is not the admin (issue #469).
    NotAdmin = 10,
    /// `require_relay_or_admin` failed: caller is neither relay nor admin.
    NotRelayOrAdmin = 11,
    /// `require_pending_admin` failed: caller is not the pending admin.
    NotPendingAdmin = 12,
    /// `require_guardian` failed: caller is not the guardian.
    NotGuardian = 13,
    /// `require_pending_admin` failed: no admin transfer is pending
    /// (issue #542). Distinct from `NotPendingAdmin` so callers can tell a
    /// missing transfer apart from a wrong caller.
    NoPendingAdmin = 14,
    /// The contract is paused; use `get_pause_state` (issue #470).
    ContractPaused = 20,
    /// A referenced entity already exists.
    AlreadyExists = 21,
    /// A referenced entity was not found.
    NotFound = 22,
    /// The contract has not been initialised.
    NotInitialised = 23,
    /// The treasury balance is too low for the withdrawal.
    InsufficientTreasuryBalance = 24,
    /// The treasury balance key is absent; the treasury has not been
    /// initialised (issue #564). Returned by `get_treasury_balance_checked`.
    TreasuryNotInitialized = 25,
    /// A tag failed validation (issue #566). The payload carries the
    /// offending tag string so callers can identify which entry was rejected.
    InvalidTag(String) = 26,
    /// `quorum_met` failed: no relay signers are registered (issue #563).
    NoRelaySigners = 25,
    /// `quorum_met` failed: the relay threshold has not been set (issue #563).
    RelayThresholdNotSet = 26,
    /// `quorum_met` failed: fewer valid signers than the threshold (issue #563).
    InsufficientRelaySigners = 27,
    /// A checked storage accessor found no value for the requested `DataKey`
    /// variant (issue #578). Returned by the `*_checked` accessors in
    /// `src/storage.rs` so callers can distinguish "not set" from a storage
    /// read failure.
    UnknownDataKey = 28,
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
    /// A relay threshold of zero was supplied (issue #540). The threshold must
    /// be at least 1 so `quorum_met` cannot be trivially satisfied.
    InvalidThreshold = 25,
}

impl core::fmt::Display for ContractError {
    fn fmt(&self, f: &mu

/* … truncated 2665 chars — edit only what you need near the top … */
