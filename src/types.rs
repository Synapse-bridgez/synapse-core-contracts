//! Shared contract types, constants and the consolidated `ContractError`.
//!
//! This module is the single home of the types every entry point in
//! `src/lib.rs`, every storage helper in `src/storage.rs` and every test
//! module in this crate refers to through `crate::types::…`. It deliberately
//! keeps the error taxonomy small: Soroban caps a `#[contracterror]` enum at
//! [`MAX_CONTRACT_ERROR_VARIANTS`] cases, so conceptually distinct failures are
//! consolidated into few variants and surfaced with well-typed context via
//! [`ContractError::code`] and [`ContractError::context`] instead. The merge
//! rules, the operational mapping and the triage flags live in
//! `docs/error-codes.md`; the alias list at the bottom of this file is its
//! code-level mirror.

use soroban_sdk::{contracterror, contracttype, Address, String, Symbol, Vec};

/// On-chain schema version of the storage/event layout shipped in this WASM.
///
/// Bump together with `schema_version` in `event_conformance_manifest.toml`
/// and the matching `[[migrations]]` entry in `migrations.toml`; the
/// schema-version guard (ADR-0003/0006) and the CI schema check refuse an
/// upgrade whose expected version is not registered.
pub const SCHEMA_VERSION: u32 = 1;

/// Soroban's hard cap on `#[contracterror]` enum cases.
pub const MAX_CONTRACT_ERROR_VARIANTS: usize = 50;

/// Pre-upgrade history length kept in instance storage (issue #97).
pub const MAX_UPGRADE_HISTORY: u32 = 10;

/// Maximum number of callback payloads accepted by `batch_register_callback`.
pub const MAX_BATCH_SIZE: u32 = 25;

/// Default per-transaction amount ceiling when no global override is set.
pub const DEFAULT_GLOBAL_MAX_AMOUNT: i128 = 5_000;

/// Maximum length of an accepted `stellar_account` strkey (SEP-23 ed25519).
pub const MAX_STELLAR_ACCOUNT_LEN: u32 = 56;
/// Maximum length of an accepted asset code.
pub const MAX_ASSET_CODE_LEN: u32 = 12;
/// Maximum length of a transaction id.
pub const MAX_TX_ID_LEN: u32 = 64;
/// Maximum length of an anchor-side transaction id.
pub const MAX_ANCHOR_TX_ID_LEN: u32 = 64;
/// Maximum length of a callback status string.
pub const MAX_CALLBACK_STATUS_LEN: u32 = 32;
/// Maximum length of a recorded Stellar transaction hash.
pub const MAX_STELLAR_HASH_LEN: u32 = 72;
/// Maximum length of a failure or cancellation reason.
pub const MAX_REASON_LEN: u32 = 64;
/// Maximum length of a param-registry name.
pub const MAX_PARAM_NAME_LEN: u32 = 32;
/// Maximum length of an anchor tier label.
pub const MAX_TIER_LABEL_LEN: u32 = 16;
/// Maximum page size accepted by `get_transactions_by_status`.
pub const MAX_STATUS_PAGE_LIMIT: u32 = 50;
/// Ledger TTL of the durable idempotency-key guard (~24 h).
#[allow(dead_code)]
pub const IDEMPOTENCY_TTL_LEDGERS: u32 = 18_000;
/// Retry budget stored per transaction (4-bit field).
pub const MAX_RETRY_COUNT: u32 = 15;
/// Default timelock for `propose_upgrade` (ADR-0004, ~24 h).
pub const DEFAULT_UPGRADE_DELAY_LEDGERS: u32 = 17_280;
/// Default timelock for `propose_relay_signer`.
#[allow(dead_code)]
pub const DEFAULT_RELAY_SIGNER_DELAY_LEDGERS: u32 = 17_280;
/// Default unbond delay when the `unbond_delay_ledgers` param is unset.
pub const DEFAULT_UNBOND_DELAY_LEDGERS: u32 = 17_280;
/// Default slash percentage in basis points (`slash_bps` param default).
pub const DEFAULT_SLASH_BPS: u32 = 10_000;
/// Default fee rate in basis points (`base_fee_bps` param default).
#[allow(dead_code)]
pub const DEFAULT_BASE_FEE_BPS: u32 = 0;
/// Approval records live in temporary storage for ~100 ledgers (ADR-0004).
#[allow(dead_code)]
pub const RELAY_APPROVAL_TTL_LEDGERS: u32 = 100;

/// Transaction lifecycle status.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransactionStatus {
    /// Registered and awaiting processing.
    Pending,
    /// Being processed by the anchor.
    Processing,
    /// Settled successfully; terminal.
    Completed,
    /// Anchor genuinely failed; terminal.
    Failed,
    /// Stopped by an operator decision; terminal.
    Cancelled,
    /// Re-opened for another processing attempt.
    Retrying,
    /// Flagged by a dispute; excluded from bulk status queries.
    Disputed,
    /// Folded into another transaction record; terminal for queries.
    Merged,
}

impl TransactionStatus {
    /// Whether the status is terminal for the state machine.
    #[allow(dead_code)]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TransactionStatus::Completed | TransactionStatus::Failed | TransactionStatus::Cancelled
        )
    }
}

/// Callback flavour carried by a registration payload.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CallbackType {
    /// No callback is requested.
    None,
    /// Invoke the callback on settlement.
    Deposit,
    /// Invoke the callback on withdrawal.
    Withdrawal,
    /// Invoke the callback on completion.
    OnComplete,
    /// Invoke the callback only on failure.
    OnFailure,
}

/// Minimal callback descriptor used by the batch ingestion tests.
#[allow(dead_code)]
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Callback {
    /// Callback identifier.
    pub id: Symbol,
    /// Address the callback is bound to.
    pub target: Address,
}

/// Anchor → relay callback payload accepted by `register_callback`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallbackPayload {
    /// Caller-supplied transaction id.
    pub transaction_id: String,
    /// SEP-23 strkey of the settled Stellar account.
    pub stellar_account: String,
    /// Settlement amount in stroops.
    pub amount: i128,
    /// Asset code of the settlement.
    pub asset_code: String,
    /// SEP-23 strkey of the asset issuer.
    pub asset_issuer: String,
    /// Idempotency key supplied by the relay service.
    pub idempotency_key: String,
    /// Anchor-side transaction id for reconciliation.
    pub anchor_transaction_id: String,
    /// Requested callback flavour.
    pub callback_type: CallbackType,
    /// Anchor-reported callback status.
    pub callback_status: String,
}

/// Durable transaction record written by `register_callback`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transaction {
    /// Transaction id (also the storage key).
    pub id: String,
    /// SEP-23 strkey of the settled Stellar account.
    pub stellar_account: String,
    /// Settlement amount in stroops.
    pub amount: i128,
    /// Asset code of the settlement.
    pub asset_code: String,
    /// SEP-23 strkey of the asset issuer.
    pub asset_issuer: String,
    /// Current lifecycle status.
    pub status: TransactionStatus,
    /// Ledger sequence of the registration.
    pub created_at_ledger: u32,
    /// Ledger sequence of the last status change.
    pub updated_at_ledger: u32,
    /// Anchor-side transaction id for reconciliation.
    pub anchor_transaction_id: String,
    /// Requested callback flavour.
    pub callback_type: CallbackType,
    /// Anchor-reported callback status.
    pub callback_status: String,
    /// Stellar ledger transaction hash recorded on completion.
    pub stellar_tx_hash: String,
    /// Failure reason recorded on the `Failed` branch.
    pub failure_reason: String,
    /// Retry attempts consumed so far (4-bit field, see [`MAX_RETRY_COUNT`]).
    pub retry_count: u32,
    /// Amount settled so far when settlement is partial.
    pub settled_amount: Option<i128>,
    /// Registering relay signer, when recorded.
    pub relay_signer: Option<Address>,
    /// Transaction this record was merged into, when merged.
    pub merged_into: Option<String>,
}

/// Evidence of two conflicting callbacks for the same transaction (#144).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlashEvidence {
    /// Transaction id the conflicting payloads reference.
    pub tx_id: String,
    /// First conflicting payload.
    pub payload_a: CallbackPayload,
    /// Second conflicting payload.
    pub payload_b: CallbackPayload,
}

/// Effective N-of-M relay signer set (ADR-0004).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelaySignerSet {
    /// Current signer set, in insertion order.
    pub signers: Vec<Address>,
    /// Distinct approvals required per gated relay call.
    pub threshold: u32,
}

/// Pending timelocked relay-signer rotation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingRelaySigner {
    /// Replacement signer awaiting finalization.
    pub signer: Address,
    /// Ledger at which the rotation may be finalized.
    pub eta_ledger: u32,
}

/// Param-registry entry returned by `get_param`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParamEntry {
    /// Parameter name.
    pub name: String,
    /// Parameter value.
    pub value: i128,
    /// Ledger sequence of the last update.
    pub updated_at_ledger: u32,
}

/// Anchor tier descriptor (#145).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnchorTier {
    /// Rebate applied to the anchor's fees, in basis points.
    pub rebate_bps: u32,
    /// Human-readable tier label.
    pub label: String,
    /// Ledger sequence of the last update.
    pub updated_at_ledger: u32,
}

/// Collateral bond record (#143).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BondRecord {
    /// Bonded signer.
    pub signer: Address,
    /// Bonded amount.
    pub amount: i128,
    /// Ledger sequence at which the bond was created or last topped up.
    pub bonded_at_ledger: u32,
}

/// Pending unbond request (#143).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnbondRequest {
    /// Unbonding signer.
    pub signer: Address,
    /// Amount moved out of the bond.
    pub amount: i128,
    /// Ledger at which `claim_unbond` becomes callable.
    pub claimable_at_ledger: u32,
}

/// Treasury configuration derived from the param registry (ADR-0008).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasuryConfig {
    /// Maximum amount withdrawable per epoch.
    pub epoch_cap: i128,
    /// Epoch window length in ledgers.
    pub epoch_length: u32,
    /// Ledger sequence at which the current epoch opened.
    pub epoch_start_ledger: u32,
}

/// Pending two-party treasury withdrawal (ADR-0008, R-06).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingWithdrawal {
    /// Amount requested for withdrawal.
    pub amount: i128,
    /// Destination that will receive the funds.
    pub destination: Address,
    /// Authorized party that proposed the withdrawal.
    pub proposer: Address,
}

/// One entry of the pre-upgrade history ring (#97).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpgradeRecord {
    /// WASM hash installed by the recorded upgrade.
    pub wasm_hash: soroban_sdk::BytesN<32>,
    /// Schema version recorded for that WASM.
    pub schema_version: u32,
    /// Ledger sequence of the upgrade.
    pub ledger: u32,
    /// Whether the upgrade also ran a storage migration.
    pub migrated: bool,
}

/// Pending timelocked upgrade (ADR-0004).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingUpgrade {
    /// Hash of the proposed WASM.
    pub wasm_hash: soroban_sdk::BytesN<32>,
    /// Schema version the proposal was validated against.
    pub expected_schema_version: u32,
    /// Ledger at which the proposal may be finalized.
    pub eta_ledger: u32,
}

/// Result of the read-only `simulate_upgrade` compatibility probe.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpgradeCompatibility {
    /// The proposed upgrade is admissible.
    Compatible,
    /// The contract has not been initialized yet.
    NotInitialised,
    /// The caller is not the admin.
    CallerNotAdmin,
    /// The proposed schema version is outside the accepted range.
    SchemaVersionMismatch,
}

/// Storage key enum. Names are part of the persistent ledger layout; never
/// rename a variant, only add new ones.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageKey {
    /// Admin address.
    Admin,
    /// Nominee of a pending two-step admin transfer.
    PendingAdmin,
    /// Legacy single relay signer (ADR-0004 migration source).
    RelaySigner,
    /// Explicit N-of-M relay signer set.
    RelaySigners,
    /// Explicit N-of-M approval threshold.
    RelayThreshold,
    /// Approvals recorded per gated relay call.
    RelayApprovals(u64),
    /// Pending timelocked relay-signer rotation.
    PendingRelaySigner,
    /// Relay-signer rotation timelock, in ledgers.
    RelaySignerDelay,
    /// Emergency pause flag.
    Paused,
    /// Schema version recorded for the installed WASM.
    SchemaVersion,
    /// Set once `initialize` has run.
    Initialised,
    /// Durable transaction records keyed by transaction id.
    Transaction(String),
    /// Idempotency-key guard (maps key → tx id).
    IdempotencyKey(String),
    /// Reverse guard: transaction id → idempotency key.
    IdempotencyTx(String),
    /// Insertion-ordered status index per status.
    StatusIndex(TransactionStatus),
    /// Forwarding route per transaction id.
    ForwardingRoute(String),
    /// Dispute queue (ids raised and not yet resolved).
    DisputeQueue,
    /// Param-registry entries keyed by name.
    Param(String),
    /// Global amount ceiling override.
    GlobalMaxAmount,
    /// Per-anchor amount ceiling keyed by anchor id.
    AnchorCeiling(String),
    /// Anchor tier keyed by anchor address.
    AnchorTier(Address),
    /// Collateral bond keyed by signer.
    Bond(Address),
    /// Pending unbond request keyed by signer.
    Unbond(Address),
    /// WASM hash currently installed.
    CurrentWasmHash,
    /// Snapshot of the state preceding the current WASM.
    PreviousUpgrade,
    /// Whether the last upgrade ran a storage migration.
    LastUpgradeMigrated,
    /// Rolling pre-upgrade history ring.
    UpgradeHistory,
    /// Pending timelocked upgrade proposal.
    PendingUpgrade,
    /// Upgrade timelock, in ledgers.
    UpgradeDelay,
    /// Admin-declared schema compatibility range (ADR-0006), lower bound.
    SchemaCompatMin,
    /// Admin-declared schema compatibility range (ADR-0006), upper bound.
    SchemaCompatMax,
    /// Snapshot persisted by `UpgradeSnapshot::store`.
    UpgradeSnapshot,
    /// Marker written by migration routines.
    MigrationMarker,
    /// Migration storage-touch counter (ADR-0005 bound).
    MigrationTouches,
    /// Monotonic treasury withdrawal id allocator.
    WithdrawalCounter,
    /// Pending treasury withdrawal.
    PendingWithdrawal,
    /// Treasury accounting balance.
    TreasuryBalance,
    /// Treasury epoch accounting: withdrawn so far this epoch.
    EpochWithdrawn,
    /// Treasury epoch accounting: ledger at which the epoch opened.
    EpochStart,
    /// Running total of accrued fees.
    TreasuryAccrued,
}

/// Coarse error category used for off-chain routing.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorCategory {
    /// Authorization failure.
    Auth,
    /// Referenced entity missing.
    Lookup,
    /// Caller-supplied arguments failed validation.
    Validation,
    /// Balance or funds insufficient for the operation.
    Funds,
    /// The state machine forbids this operation.
    State,
    /// Dispute lifecycle conflict.
    Dispute,
    /// Invariant violation requiring investigation.
    Internal,
}

/// Fixed-shape, well-typed error context surfaced to off-chain consumers.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ErrorContext {
    /// Coarse classification used for routing.
    pub category: ErrorCategory,
    /// Whether the same call may be retried unchanged.
    pub retry_safe: bool,
    /// Whether the failure should page an operator.
    pub alert_worthy: bool,
    /// Identifier of the affected entity; `0` when not applicable.
    pub subject: u32,
}

/// Consolidated contract error taxonomy.
///
/// The consolidation rules are documented in `docs/error-codes.md`: category
/// is always preserved, disambiguating detail is carried by the emitted event
/// rather than by extra variants, and codes are stable. Conceptually distinct
/// failures referenced elsewhere in the tree (and by the issue texts) are
/// provided as associated-const aliases of their consolidated variant, listed
/// at the bottom of this module, so call sites can use the precise name while
/// the on-chain code stays one of the numbered cases below.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum ContractError {
    /// Caller failed an authorization check.
    Unauthorized = 1,
    /// Referenced entity does not exist.
    NotFound = 2,
    /// Arguments failed validation.
    InvalidInput = 3,
    /// Entity already present; drop the call.
    AlreadyExists = 4,
    /// Balance too low to satisfy the operation.
    InsufficientFunds = 5,
    /// Operation attempted against a closed dispute.
    DisputeClosed = 6,
    /// Transient state mismatch; safe to retry.
    StateConflict = 7,
    /// Invariant violation; requires investigation.
    Internal = 8,
    /// The contract is paused for ingestion and mutation.
    ContractPaused = 9,
    /// The requested amount exceeds the applicable ceiling.
    AmountCeilingExceeded = 10,
    /// The batch exceeds its conservative resource budget.
    BatchBudgetExceeded = 11,
    /// The pre-upgrade snapshot could not be captured (#625).
    SnapshotUnavailable = 12,
    /// The relay signer set is empty, so no threshold can apply (#624).
    SignerSetEmpty = 13,
    /// A withdrawal restated different terms than the recorded proposal.
    WithdrawalProposalMismatch = 14,
    /// The withdrawal would exceed the per-epoch treasury cap.
    WithdrawalCapExceeded = 15,
}

/// Compile-time guard: the taxonomy must stay inside Soroban's 50-case cap.
pub const CONTRACT_ERROR_VARIANT_COUNT: usize = 15;

const _: () = assert!(CONTRACT_ERROR_VARIANT_COUNT <= MAX_CONTRACT_ERROR_VARIANTS);

impl ContractError {
    /// Stable numeric code for this failure, as listed in
    /// `docs/error-codes.md`. Never reused or renumbered.
    pub const fn code(&self) -> u32 {
        match self {
            ContractError::Unauthorized => 1,
            ContractError::NotFound => 2,
            ContractError::InvalidInput => 3,
            ContractError::AlreadyExists => 4,
            ContractError::InsufficientFunds => 5,
            ContractError::DisputeClosed => 6,
            ContractError::StateConflict => 7,
            ContractError::Internal => 8,
            ContractError::ContractPaused => 9,
            ContractError::AmountCeilingExceeded => 10,
            ContractError::BatchBudgetExceeded => 11,
            ContractError::SnapshotUnavailable => 12,
            ContractError::SignerSetEmpty => 13,
            ContractError::WithdrawalProposalMismatch => 14,
            ContractError::WithdrawalCapExceeded => 15,
        }
    }

    /// Coarse category used for off-chain routing.
    pub const fn category(&self) -> ErrorCategory {
        match self {
            ContractError::Unauthorized | ContractError::WithdrawalProposalMismatch => {
                ErrorCategory::Auth
            }
            ContractError::NotFound => ErrorCategory::Lookup,
            ContractError::InvalidInput
            | ContractError::AmountCeilingExceeded
            | ContractError::BatchBudgetExceeded => ErrorCategory::Validation,
            ContractError::InsufficientFunds | ContractError::WithdrawalCapExceeded => {
                ErrorCategory::Funds
            }
            ContractError::StateConflict | ContractError::ContractPaused => ErrorCategory::State,
            ContractError::DisputeClosed => ErrorCategory::Dispute,
            ContractError::Internal | ContractError::SnapshotUnavailable => ErrorCategory::Internal,
            ContractError::SignerSetEmpty => ErrorCategory::State,
        }
    }

    /// Whether the same call may be re-submitted unchanged.
    pub const fn retry_safe(&self) -> bool {
        matches!(self, ContractError::StateConflict)
    }

    /// Whether the failure should page an operator.
    pub const fn alert_worthy(&self) -> bool {
        matches!(
            self,
            ContractError::Unauthorized
                | ContractError::Internal
                | ContractError::SnapshotUnavailable
                | ContractError::SignerSetEmpty
                | ContractError::WithdrawalProposalMismatch
        )
    }

    /// Well-typed context for off-chain triage; `subject` is `0` because the
    /// disambiguating detail for a consolidated code is carried by the event
    /// emitted for the failed operation (see `docs/error-codes.md`).
    pub const fn context(&self) -> ErrorContext {
        ErrorContext {
            category: self.category(),
            retry_safe: self.retry_safe(),
            alert_worthy: self.alert_worthy(),
            subject: 0,
        }
    }
}

// ─── Consolidated-concept aliases ────────────────────────────────────────────
//
// Associated consts (not extra enum cases) so the precise concept names used
// across the entry points, tests and issue texts keep compiling while the
// on-chain taxonomy stays within the 50-case cap. Each alias resolves to the
// consolidated variant documented for it in `docs/error-codes.md`.

impl ContractError {
    /// Alias of [`ContractError::Unauthorized`].
    pub const Unauthorised: Self = Self::Unauthorized;
    /// Alias of [`ContractError::Unauthorized`].
    pub const NotAuthorized: Self = Self::Unauthorized;
    /// Alias of [`ContractError::Unauthorized`]; the withdrawal co-signer was
    /// not the relay signer.
    pub const WithdrawalNotRelaySigner: Self = Self::Unauthorized;
    /// Alias of [`ContractError::Unauthorized`].
    pub const NotRelaySigner: Self = Self::Unauthorized;
    /// Alias of [`ContractError::NotFound`]; the contract was never
    /// initialized.
    pub const NotInitialised: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const NotInitialized: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const TransactionNotFound: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const ParamNotFound: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const AnchorTierNotFound: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const NoPendingUnbond: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const NoPendingWithdrawal: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`].
    pub const NoPendingAdminTransfer: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`]; nothing is pending to act on.
    pub const NoPendingChange: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`]; the upgrade history is empty.
    pub const NothingToRollback: Self = Self::NotFound;
    /// Alias of [`ContractError::NotFound`]; the migration id is unknown.
    pub const UnknownMigration: Self = Self::NotFound;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidPayload: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const StringTooLong: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidStellarAccount: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidAssetCode: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidAssetIssuer: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidAmount: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const MissingIdempotencyKey: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidParamName: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidParamValue: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidTierLabel: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidRebateBps: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidBatchSize: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidDelay: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`]; the requested threshold is
    /// not a valid quorum for the current signer set.
    pub const InvalidThreshold: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidPageLimit: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidAdminNominee: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidWithdrawalAmount: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidBondAmount: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`].
    pub const InvalidSlashEvidence: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`]; merging a transaction into
    /// itself is rejected as malformed input.
    pub const MergeSelf: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`]; the caller-declared schema
    /// version failed the upgrade guard (ADR-0003/0006).
    pub const SchemaVersionMismatch: Self = Self::InvalidInput;
    /// Alias of [`ContractError::InvalidInput`]; the declared compatibility
    /// range excludes the live schema version (ADR-0006).
    pub const InvalidSchemaCompatRange: Self = Self::InvalidInput;
    /// Alias of [`ContractError::AlreadyExists`].
    pub const AlreadyInitialised: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`].
    pub const AlreadyInitialized: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`]; the idempotency key was
    /// already consumed by a different transaction id.
    pub const DuplicateRequest: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`]; completing an already
    /// completed transaction.
    pub const DuplicateSettled: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`]; appending a signer the
    /// N-of-M set already contains.
    pub const SignerAlreadyExists: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`]; an unbond request is
    /// already pending for the signer.
    pub const UnbondAlreadyPending: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::AlreadyExists`].
    pub const AlreadyMerged: Self = Self::AlreadyExists;
    /// Alias of [`ContractError::InsufficientFunds`].
    pub const InsufficientBond: Self = Self::InsufficientFunds;
    /// Alias of [`ContractError::InsufficientFunds`].
    pub const InsufficientTreasuryBalance: Self = Self::InsufficientFunds;
    /// Alias of [`ContractError::StateConflict`]; the source status cannot
    /// reach the requested transition.
    pub const InvalidStatusTransition: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; a terminal transaction
    /// cannot be cancelled.
    pub const CannotCancel: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the transaction is already
    /// cancelled.
    pub const AlreadyCancelled: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the retry budget is spent.
    pub const RetryLimitExceeded: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the upgrade timelock has
    /// not elapsed yet (ADR-0004).
    pub const TimelockNotElapsed: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; a timelock is required for
    /// this operation and none is configured.
    pub const TimelockRequired: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the unbond delay has not
    /// elapsed yet.
    pub const UnbondDelayNotElapsed: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the approval quorum was
    /// not reached for the gated relay call.
    pub const QuorumNotMet: Self = Self::StateConflict;
    /// Alias of [`ContractError::StateConflict`]; the recorded upgrade ran a
    /// migration, so it cannot be rolled back (ADR-0005).
    pub const UpgradeNotReversible: Self = Self::StateConflict;
    /// Alias of [`ContractError::Internal`]; the post-upgrade self-check
    /// rejected the new WASM's state.
    pub const SelfCheckFailed: Self = Self::Internal;
    /// Alias of [`ContractError::Internal`]; a migration routine failed or
    /// exceeded its storage-touch bound (ADR-0005).
    pub const MigrationFailed: Self = Self::Internal;
    /// Alias of [`ContractError::Internal`]; an accounting addition
    /// overflowed and the call was aborted (ADR-0008).
    pub const ArithmeticOverflow: Self = Self::Internal;
    /// Alias of [`ContractError::Internal`]; treasury accounting requires
    /// both epoch params to be configured (ADR-0008).
    pub const TreasuryNotConfigured: Self = Self::Internal;
}

// The pre-upgrade snapshot type lives with the migration tooling that owns its
// capture/store/load lifecycle (issue #625); re-exported here because the tests
// and entry points reference it through `crate::types::UpgradeSnapshot`.
pub use crate::migration::UpgradeSnapshot;
