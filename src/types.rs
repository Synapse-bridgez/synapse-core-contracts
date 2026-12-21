//! Shared types, storage keys, and error codes for `synapse-core-contract`.
//!
//! All persistent state is keyed through [`StorageKey`] so that storage layout
//! changes are explicit and auditable. Error codes are stable `u32` values
//! exposed to callers via [`ContractError`].

use soroban_sdk::{contracterror, contracttype, Address, BytesN, String};

/// Maximum number of tags allowed per transaction (issue #471).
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
pub struct PauseState {
    pub paused: bool,
    pub reason: Option<String>,
}

/// Lifecycle status of a registered transaction.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum TransactionStatus {
    Pending = 0,
    Completed = 1,
    Failed = 2,
    Processing = 3,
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
    InvalidTag = 26,
    /// `quorum_met` failed: fewer valid signers than the threshold (issue #563).
    InsufficientRelaySigners = 27,
    /// The contract has already been initialised.
    AlreadyInitialised = 28,
    /// A relay threshold of zero was supplied (issue #540). The threshold must
    /// be at least 1 so `quorum_met` cannot be trivially satisfied.
    InvalidThreshold = 29,
    /// An unrecognised schema change direction was supplied (issue #622).
    UnknownSchemaChangeDirection = 30,
}
