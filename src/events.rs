//! Event definitions and emission helpers for the contract.
//!
//! # Wire format
//!
//! Every event is published with exactly two topics and a typed struct
//! payload (see `EVENTS.md` §1 and `docs/event-consumer-guide.md` §1):
//!
//! ```text
//! topics: [ Symbol("synapse"), Symbol("<topic>") ]
//! data:   #[contracttype] struct, encoded as an XDR map keyed by field name
//! ```
//!
//! Off-chain consumers filter on `topics[0] == "synapse"` and dispatch on
//! `topics[1]`. The catalogue of every `topics[1]` value, together with the
//! struct each one carries, is the `EVENTS.md` §2 table; that table is
//! cross-checked against `event_conformance_manifest.toml` and against the
//! `#[contracttype]` structs in this module by the conformance and snapshot
//! suites (`src/test_events_conformance.rs`, `src/test_event_snapshots.rs`).
//! Any change here must land in the same commit as the matching change to
//! `EVENTS.md`, the manifest, and — when payload bytes change — the committed
//! fixtures under `fixtures/event_snapshots/`.
//!
//! # Ordering guarantees
//!
//! Where a single entry point emits more than one event, the relative order
//! is a documented guarantee and is asserted by dedicated ordering tests
//! (see `EVENTS.md` §6). The canonical example is `complete_transaction`,
//! which emits `status` **then** `done` (see [`emit_status_then_done`]);
//! `set_forwarding_route` emits its forwarding-intent event strictly last.
//!
//! # Idempotency and failure behaviour
//!
//! Event publication is append-only: `env.events().publish` never fails and
//! never mutates contract state, so emitters are safe to call from any
//! success path. Re-emission is *not* idempotent — calling an emitter twice
//! produces two ledger events — which is why the entry points in
//! `src/lib.rs` call emitters exactly once, after the corresponding durable
//! write has succeeded. An idempotent replay of `register_callback`, for
//! example, returns the original `tx_id` and emits nothing (asserted by the
//! `register_callback_idempotent_replay` snapshot fixture). Consumers must
//! therefore treat event payloads as *advisory notification*, never as the
//! source of truth; `docs/event-finality.md` describes the polling, cursor
//! recovery and retention windows that follow from Stellar's finality model.

use soroban_sdk::{contracttype, symbol_short, Address, BytesN, Env, String, Symbol};

use crate::types::TransactionStatus;

/// `topics[0]` for every event emitted by this contract.
pub const TOPIC_NAMESPACE: Symbol = symbol_short!("synapse");

// ─── Topic symbols (`topics[1]`) ────────────────────────────────────────────
//
// Kept as `&'static str` constants so the conformance suite can compare them
// with the topics catalogued in `event_conformance_manifest.toml` and
// `EVENTS.md` §2, and as `Symbol` constants for the emitters below.

/// Topic for the contract-initialized event.
pub const EVENT_INIT: &str = "init";
/// Topic for transaction-registration events.
pub const EVENT_REG: &str = "reg";
/// Topic for transaction status-transition events.
pub const EVENT_STATUS: &str = "status";
/// Topic for transaction-completion events.
pub const EVENT_DONE: &str = "done";
/// Topic for transaction-failure events.
pub const EVENT_FAIL: &str = "fail";
/// Topic for transaction-cancellation events.
pub const EVENT_CANCEL: &str = "cancel";
/// Topic for admin-transfer proposal events.
pub const EVENT_PROPOSE: &str = "propose";
/// Topic for admin-transfer acceptance events.
pub const EVENT_ADMIN: &str = "admin";
/// Topic for relay-signer rotation events.
pub const EVENT_RELAY: &str = "relay";
/// Topic for relay-signer set membership events (added member).
pub const EVENT_RELAY_SIGNER_ADDED: &str = "rs_add";
/// Topic for relay-signer set membership events (removed member).
pub const EVENT_RELAY_SIGNER_REMOVED: &str = "rs_rm";
/// Topic for relay-signer change proposal events.
pub const EVENT_RELAY_SIGNER_PROPOSED: &str = "rs_prop";
/// Topic for relay-signer change cancellation events.
pub const EVENT_RELAY_SIGNER_CANCELLED: &str = "rs_canc";
/// Topic for pause / unpause events.
pub const EVENT_PAUSE: &str = "pause";
/// Topic for upgrade-applied events.
pub const EVENT_UPGRADE: &str = "upgrade";
/// Topic for upgrade proposal events (ADR-0004 timelocked upgrade).
pub const EVENT_UPGRADE_PROPOSED: &str = "up_prop";
/// Topic for upgrade proposal cancellation events.
pub const EVENT_UPGRADE_CANCELLED: &str = "up_can";
/// Topic for upgrade finalization events.
pub const EVENT_UPGRADE_FINALIZED: &str = "up_fin";
/// Topic for upgrade rollback events (issue #627).
pub const EVENT_UPGRADE_ROLLBACK: &str = "rollback";
/// Topic for migration-executed events (ADR-0005).
pub const EVENT_MIGRATE: &str = "migrate";
/// Topic for post-upgrade self-check success events.
pub const EVENT_SELF_CHECK_PASSED: &str = "chk_pass";
/// Topic for post-upgrade self-check failure events.
pub const EVENT_SELF_CHECK_FAILED: &str = "chk_fail";
/// Topic for fee-accrual events (ADR-0008).
pub const EVENT_FEE: &str = "fee";
/// Topic for treasury-withdrawal proposal events.
pub const EVENT_WITHDRAWAL_PROPOSED: &str = "wprop";
/// Topic for treasury-withdrawal execution events.
pub const EVENT_WITHDRAWAL_EXECUTED: &str = "wexec";
/// Topic for batch-ingestion summary events.
pub const EVENT_BATCH: &str = "batch";
/// Topic for dispute-raised events.
pub const EVENT_DISPUTE_RAISED: &str = "dispute";
/// Topic for dispute-resolved events.
pub const EVENT_DISPUTE_RESOLVED: &str = "dsprslvd";
/// Topic for param-registry mutation events (tracked as uncatalogued in
/// `EVENTS.md` §2 — see the snapshot suite's `UNCATALOGUED_TOPICS`).
pub const EVENT_PARAM: &str = "param";
/// Topic for collateral-bonded events.
pub const EVENT_COLLATERAL_BONDED: &str = "bonded";
/// Topic for collateral-unbond-request events.
pub const EVENT_COLLATERAL_UNBOND_REQUESTED: &str = "unbondrq";
/// Topic for unbond-claim events.
pub const EVENT_UNBOND_CLAIMED: &str = "unbondcl";
/// Topic for signer-slashing events.
pub const EVENT_SIGNER_SLASHED: &str = "slashed";
/// Topic for anchor-tier mutation events.
pub const EVENT_ANCHOR_TIER_SET: &str = "tierset";
/// Topic for fee-rebate computation events.
pub const EVENT_FEE_REBATE_COMPUTED: &str = "rebate";
/// Topic for duplicate-merge events (recovery entry point).
pub const EVENT_MERGED: &str = "merged";
/// Topic for transaction-retry events.
pub const EVENT_RETRY: &str = "retry";
/// Topic for partial-settlement events.
pub const EVENT_PARTIAL: &str = "partial";
/// Topic for forwarding-intent events; emitted strictly last by
/// `set_forwarding_route` (see `EVENTS.md` §6).
pub const EVENT_FORWARDING_INTENT: &str = "fwd";

/// `Symbol` form of [`EVENT_INIT`], used as `topics[1]` when publishing.
pub const TOPIC_INIT: Symbol = symbol_short!("init");
/// `Symbol` form of [`EVENT_REG`].
pub const TOPIC_REG: Symbol = symbol_short!("reg");
/// `Symbol` form of [`EVENT_STATUS`].
pub const TOPIC_STATUS: Symbol = symbol_short!("status");
/// `Symbol` form of [`EVENT_DONE`].
pub const TOPIC_DONE: Symbol = symbol_short!("done");
/// `Symbol` form of [`EVENT_FAIL`].
pub const TOPIC_FAIL: Symbol = symbol_short!("fail");
/// `Symbol` form of [`EVENT_CANCEL`].
pub const TOPIC_CANCEL: Symbol = symbol_short!("cancel");
/// `Symbol` form of [`EVENT_PROPOSE`].
pub const TOPIC_PROPOSE: Symbol = symbol_short!("propose");
/// `Symbol` form of [`EVENT_ADMIN`].
pub const TOPIC_ADMIN: Symbol = symbol_short!("admin");
/// `Symbol` form of [`EVENT_RELAY`].
pub const TOPIC_RELAY: Symbol = symbol_short!("relay");
/// `Symbol` form of [`EVENT_RELAY_SIGNER_ADDED`].
pub const TOPIC_RELAY_SIGNER_ADDED: Symbol = symbol_short!("rs_add");
/// `Symbol` form of [`EVENT_RELAY_SIGNER_REMOVED`].
pub const TOPIC_RELAY_SIGNER_REMOVED: Symbol = symbol_short!("rs_rm");
/// `Symbol` form of [`EVENT_RELAY_SIGNER_PROPOSED`].
pub const TOPIC_RELAY_SIGNER_PROPOSED: Symbol = symbol_short!("rs_prop");
/// `Symbol` form of [`EVENT_RELAY_SIGNER_CANCELLED`].
pub const TOPIC_RELAY_SIGNER_CANCELLED: Symbol = symbol_short!("rs_canc");
/// `Symbol` form of [`EVENT_PAUSE`].
pub const TOPIC_PAUSE: Symbol = symbol_short!("pause");
/// `Symbol` form of [`EVENT_UPGRADE`].
pub const TOPIC_UPGRADE: Symbol = symbol_short!("upgrade");
/// `Symbol` form of [`EVENT_UPGRADE_PROPOSED`].
pub const TOPIC_UPGRADE_PROPOSED: Symbol = symbol_short!("up_prop");
/// `Symbol` form of [`EVENT_UPGRADE_CANCELLED`].
pub const TOPIC_UPGRADE_CANCELLED: Symbol = symbol_short!("up_can");
/// `Symbol` form of [`EVENT_UPGRADE_FINALIZED`].
pub const TOPIC_UPGRADE_FINALIZED: Symbol = symbol_short!("up_fin");
/// `Symbol` form of [`EVENT_UPGRADE_ROLLBACK`].
pub const TOPIC_UPGRADE_ROLLBACK: Symbol = symbol_short!("rollback");
/// `Symbol` form of [`EVENT_MIGRATE`].
pub const TOPIC_MIGRATE: Symbol = symbol_short!("migrate");
/// `Symbol` form of [`EVENT_SELF_CHECK_PASSED`].
pub const TOPIC_SELF_CHECK_PASSED: Symbol = symbol_short!("chk_pass");
/// `Symbol` form of [`EVENT_SELF_CHECK_FAILED`].
pub const TOPIC_SELF_CHECK_FAILED: Symbol = symbol_short!("chk_fail");
/// `Symbol` form of [`EVENT_FEE`].
pub const TOPIC_FEE: Symbol = symbol_short!("fee");
/// `Symbol` form of [`EVENT_WITHDRAWAL_PROPOSED`].
pub const TOPIC_WITHDRAWAL_PROPOSED: Symbol = symbol_short!("wprop");
/// `Symbol` form of [`EVENT_WITHDRAWAL_EXECUTED`].
pub const TOPIC_WITHDRAWAL_EXECUTED: Symbol = symbol_short!("wexec");
/// `Symbol` form of [`EVENT_BATCH`].
pub const TOPIC_BATCH: Symbol = symbol_short!("batch");
/// `Symbol` form of [`EVENT_DISPUTE_RAISED`].
pub const TOPIC_DISPUTE_RAISED: Symbol = symbol_short!("dispute");
/// `Symbol` form of [`EVENT_DISPUTE_RESOLVED`].
pub const TOPIC_DISPUTE_RESOLVED: Symbol = symbol_short!("dsprslvd");
/// `Symbol` form of [`EVENT_PARAM`].
pub const TOPIC_PARAM: Symbol = symbol_short!("param");
/// `Symbol` form of [`EVENT_COLLATERAL_BONDED`].
pub const TOPIC_COLLATERAL_BONDED: Symbol = symbol_short!("bonded");
/// `Symbol` form of [`EVENT_COLLATERAL_UNBOND_REQUESTED`].
pub const TOPIC_COLLATERAL_UNBOND_REQUESTED: Symbol = symbol_short!("unbondrq");
/// `Symbol` form of [`EVENT_UNBOND_CLAIMED`].
pub const TOPIC_UNBOND_CLAIMED: Symbol = symbol_short!("unbondcl");
/// `Symbol` form of [`EVENT_SIGNER_SLASHED`].
pub const TOPIC_SIGNER_SLASHED: Symbol = symbol_short!("slashed");
/// `Symbol` form of [`EVENT_ANCHOR_TIER_SET`].
pub const TOPIC_ANCHOR_TIER_SET: Symbol = symbol_short!("tierset");
/// `Symbol` form of [`EVENT_FEE_REBATE_COMPUTED`].
pub const TOPIC_FEE_REBATE_COMPUTED: Symbol = symbol_short!("rebate");
/// `Symbol` form of [`EVENT_MERGED`].
pub const TOPIC_MERGED: Symbol = symbol_short!("merged");
/// `Symbol` form of [`EVENT_RETRY`].
pub const TOPIC_RETRY: Symbol = symbol_short!("retry");
/// `Symbol` form of [`EVENT_PARTIAL`].
pub const TOPIC_PARTIAL: Symbol = symbol_short!("partial");
/// `Symbol` form of [`EVENT_FORWARDING_INTENT`].
pub const TOPIC_FORWARDING_INTENT: Symbol = symbol_short!("fwd");

// ─── Payload structs ─────────────────────────────────────────────────────────
//
// Field names, types and declaration order are locked by
// `event_conformance_manifest.toml` and pinned byte-for-byte by the fixtures
// under `fixtures/event_snapshots/`. Additive changes must be trailing-field
// only and must update all four artefacts in one commit.

/// Payload for the `init` event emitted exactly once by `initialize`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventInitialised {
    /// The admin address stored during initialization.
    pub admin: Address,
    /// The relay signer address stored during initialization.
    pub relay_signer: Address,
    /// Ledger sequence at which initialization happened.
    pub ledger: u32,
}

/// Payload for the `reg` event emitted on the first write of a transaction.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionRegistered {
    /// The newly allocated transaction id.
    pub tx_id: String,
    /// Stellar account of the settled payment.
    pub stellar_account: String,
    /// Amount of the payment, in stroops.
    pub amount: i128,
    /// Asset code of the payment.
    pub asset_code: String,
    /// Anchor-side transaction id, for reconciliation.
    pub anchor_transaction_id: String,
    /// Ledger sequence of the registration.
    pub ledger: u32,
}

/// Payload for the `status` event emitted on every lifecycle transition.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventStatusChanged {
    /// The transitioned transaction id.
    pub tx_id: String,
    /// Status before the transition.
    pub old_status: TransactionStatus,
    /// Status after the transition.
    pub new_status: TransactionStatus,
    /// Ledger sequence of the transition.
    pub ledger: u32,
}

/// Payload for the `done` event emitted by `complete_transaction`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionCompleted {
    /// The completed transaction id.
    pub tx_id: String,
    /// Stellar ledger transaction hash recorded for audit.
    pub stellar_tx_hash: String,
    /// Ledger sequence of the completion.
    pub ledger: u32,
}

/// Payload for the `fail` event emitted by `fail_transaction`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionFailed {
    /// The failed transaction id.
    pub tx_id: String,
    /// Human-readable failure reason.
    pub reason: String,
    /// Ledger sequence of the failure.
    pub ledger: u32,
}

/// Payload for the `cancel` event emitted by `cancel_transaction`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionCancelled {
    /// The cancelled transaction id.
    pub tx_id: String,
    /// Human-readable cancellation reason.
    pub reason: String,
    /// Ledger sequence of the cancellation.
    pub ledger: u32,
}

/// Payload for the `propose` event emitted by `propose_admin`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventAdminTransferProposed {
    /// Admin that initiated the two-step transfer.
    pub current_admin: Address,
    /// Nominee that may accept the transfer.
    pub proposed_admin: Address,
    /// Ledger sequence of the proposal.
    pub ledger: u32,
}

/// Payload for the `admin` event emitted by `accept_admin`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventAdminTransferred {
    /// Admin before the transfer.
    pub old_admin: Address,
    /// Admin after the transfer.
    pub new_admin: Address,
    /// Ledger sequence of the transfer.
    pub ledger: u32,
}

/// Payload for the `relay` event emitted by `set_relay_signer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRelaySignerRotated {
    /// Relay signer active before the rotation.
    pub old_signer: Address,
    /// Relay signer active after the rotation.
    pub new_signer: Address,
    /// Ledger sequence of the rotation.
    pub ledger: u32,
}

/// Payload for the `rs_add` event emitted by `add_relay_signer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRelaySignerAdded {
    /// Admin that performed the membership change.
    pub admin: Address,
    /// The signer appended to the N-of-M set.
    pub signer: Address,
    /// Ledger sequence of the change.
    pub ledger: u32,
}

/// Payload for the `rs_rm` event emitted by `remove_relay_signer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRelaySignerRemoved {
    /// Admin that performed the membership change.
    pub admin: Address,
    /// The signer removed from the N-of-M set.
    pub signer: Address,
    /// Ledger sequence of the change.
    pub ledger: u32,
}

/// Payload for the `rs_prop` event emitted by `propose_relay_signer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRelaySignerChangeProposed {
    /// Admin that proposed the rotation.
    pub admin: Address,
    /// The pending replacement signer.
    pub pending_signer: Address,
    /// Ledger at which the change may be finalized.
    pub eta_ledger: u32,
    /// Ledger sequence of the proposal.
    pub ledger: u32,
}

/// Payload for the `rs_canc` event emitted by `cancel_relay_signer_change`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventRelaySignerChangeCancelled {
    /// Admin that cancelled the pending rotation.
    pub admin: Address,
    /// Ledger sequence of the cancellation.
    pub ledger: u32,
}

/// Payload for the `pause` event emitted by `pause` and `unpause`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventPauseToggled {
    /// `true` when the contract is now paused.
    pub paused: bool,
    /// Admin that toggled the pause state.
    pub admin: Address,
    /// Ledger sequence of the toggle.
    pub ledger: u32,
}

/// Payload for the `upgrade` event emitted by `upgrade`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventContractUpgraded {
    /// Admin that authorized the upgrade.
    pub admin: Address,
    /// Hash of the freshly installed WASM.
    pub new_wasm_hash: BytesN<32>,
    /// Ledger sequence of the upgrade.
    pub ledger: u32,
    /// Schema version the upgrade was validated against.
    pub schema_version: u32,
}

/// Payload for the `up_prop` event emitted by `propose_upgrade`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeProposed {
    /// Admin that proposed the upgrade.
    pub admin: Address,
    /// Hash of the proposed WASM.
    pub wasm_hash: BytesN<32>,
    /// Schema version the proposal was validated against.
    pub schema_version: u32,
    /// Ledger at which the proposal may be finalized.
    pub eta_ledger: u32,
    /// Ledger sequence of the proposal.
    pub ledger: u32,
}

/// Payload for the `up_can` event emitted by `cancel_upgrade`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeCancelled {
    /// Admin that cancelled the pending upgrade.
    pub admin: Address,
    /// Hash of the cancelled WASM proposal.
    pub wasm_hash: BytesN<32>,
    /// Ledger sequence of the cancellation.
    pub ledger: u32,
}

/// Payload for the `up_fin` event emitted by `finalize_upgrade`.
///
/// `up_fin` is the terminal event of the timelocked upgrade flow: it is
/// emitted only after every preceding upgrade-lifecycle event of the same
/// invocation (see `EVENTS.md` §6).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeFinalized {
    /// Admin that finalized the upgrade.
    pub admin: Address,
    /// Hash of the installed WASM.
    pub wasm_hash: BytesN<32>,
    /// Schema version the upgrade was validated against.
    pub schema_version: u32,
    /// Ledger sequence of the finalization.
    pub ledger: u32,
}

/// Payload for the `rollback` event emitted by `rollback_upgrade` (#627).
///
/// Restores the upgrade lifecycle's terminal-event symmetry: `rollback`
/// reports the WASM hash and schema version the contract was restored to,
/// and it is the only event `rollback_upgrade` emits on its success path.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeRolledBack {
    /// Admin that authorized the rollback.
    pub admin: Address,
    /// Hash of the WASM restored by the rollback.
    pub restored_wasm_hash: BytesN<32>,
    /// Schema version recorded for the restored WASM.
    pub schema_version: u32,
    /// Ledger sequence of the rollback.
    pub ledger: u32,
}

/// Payload for the `migrate` event emitted by `upgrade_and_migrate`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventMigrationExecuted {
    /// Registry id of the migration routine that ran.
    pub migration_id: u32,
    /// Admin that authorized the migrating upgrade.
    pub caller: Address,
    /// Ledger sequence of the migration.
    pub ledger: u32,
}

/// Payload for the `chk_pass` event emitted by the post-upgrade self-check.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeSelfCheckPassed {
    /// Schema version the self-check validated.
    pub schema_version: u32,
    /// Ledger sequence of the check.
    pub ledger: u32,
}

/// Payload for the `chk_fail` event emitted by the post-upgrade self-check.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUpgradeSelfCheckFailed {
    /// Schema version the self-check was validating.
    pub schema_version: u32,
    /// Ledger sequence of the check.
    pub ledger: u32,
}

/// Payload for the `fee` event emitted on fee accrual (ADR-0008).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventFeeAccrued {
    /// The completed transaction the fee was accrued for.
    pub tx_id: String,
    /// Fee accrued by this completion.
    pub fee_amount: i128,
    /// Treasury balance after the accrual.
    pub treasury_balance: i128,
    /// Ledger sequence of the accrual.
    pub ledger: u32,
}

/// Payload for the `wprop` event emitted by `propose_withdrawal`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventWithdrawalProposed {
    /// Authorized party that proposed the withdrawal.
    pub proposed_by: Address,
    /// Amount requested for withdrawal.
    pub amount: i128,
    /// Destination that will receive the funds.
    pub destination: Address,
    /// Ledger sequence of the proposal.
    pub ledger: u32,
}

/// Payload for the `wexec` event emitted by `authorize_withdrawal`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventWithdrawalExecuted {
    /// Authorized party that co-authorized the withdrawal.
    pub authorized_by: Address,
    /// Amount withdrawn.
    pub amount: i128,
    /// Destination that received the funds.
    pub destination: Address,
    /// Treasury balance after the withdrawal.
    pub treasury_balance: i128,
}

/// Payload for the `batch` summary event emitted by
/// `batch_register_callback`; always the last event of that invocation.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventBatchProcessed {
    /// The caller that submitted the batch.
    pub caller: Address,
    /// Number of items accepted from the batch.
    pub batch_size: u32,
    /// Transaction id of the first accepted item.
    pub first_tx_id: String,
    /// Transaction id of the last accepted item.
    pub last_tx_id: String,
    /// Ledger sequence of the batch.
    pub ledger: u32,
}

/// Payload for the `dispute` event emitted by `dispute_transaction`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventDisputeRaised {
    /// The disputed transaction id.
    pub tx_id: String,
    /// Human-readable dispute reason.
    pub reason: String,
    /// Address that raised the dispute.
    pub caller: Address,
    /// Ledger sequence of the dispute.
    pub ledger: u32,
}

/// Payload for the `dsprslvd` event emitted by `resolve_dispute`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventDisputeResolved {
    /// The resolved transaction id.
    pub tx_id: String,
    /// Whether the dispute was upheld.
    pub upheld: bool,
    /// Address that resolved the dispute.
    pub caller: Address,
    /// Ledger sequence of the resolution.
    pub ledger: u32,
}

/// Payload for the `param` event emitted by `set_param`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventParamSet {
    /// Admin that set the parameter.
    pub admin: Address,
    /// Parameter name.
    pub name: String,
    /// Parameter value.
    pub value: i128,
    /// Ledger sequence of the change.
    pub ledger: u32,
}

/// Payload for the `bonded` event emitted by `bond_collateral`.
///
/// `amount` is the increment added by this call; `total` is the resulting
/// bonded balance after the top-up.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventCollateralBonded {
    /// Signer whose bond grew.
    pub signer: Address,
    /// Amount added by this call.
    pub amount: i128,
    /// Bonded balance after the top-up.
    pub total: i128,
    /// Ledger sequence of the bond.
    pub ledger: u32,
}

/// Payload for the `unbondrq` event emitted by `unbond_collateral`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventCollateralUnbondRequested {
    /// Signer requesting the unbond.
    pub signer: Address,
    /// Amount moved into the pending unbond request.
    pub amount: i128,
    /// Ledger at which `claim_unbond` becomes callable.
    pub claimable_at_ledger: u32,
    /// Ledger sequence of the request.
    pub ledger: u32,
}

/// Payload for the `unbondcl` event emitted by `claim_unbond`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventUnbondClaimed {
    /// Signer whose unbond was claimed.
    pub signer: Address,
    /// Amount released back to the signer.
    pub amount: i128,
    /// Ledger sequence of the claim.
    pub ledger: u32,
}

/// Payload for the `slashed` event emitted by `slash_signer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventSignerSlashed {
    /// The slashed signer.
    pub signer: Address,
    /// Admin that authorized the slash.
    pub caller: Address,
    /// Transaction id the conflicting evidence referenced.
    pub evidence_tx_id: String,
    /// Amount removed by the slash.
    pub slashed_amount: i128,
    /// Bond remaining after the slash.
    pub remaining_bond: i128,
    /// Ledger sequence of the slash.
    pub ledger: u32,
}

/// Payload for the `tierset` event emitted by `set_anchor_tier`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventAnchorTierSet {
    /// Admin that set the tier.
    pub admin: Address,
    /// Anchor whose tier was set.
    pub anchor: Address,
    /// Rebate in basis points applied to the anchor.
    pub rebate_bps: u32,
    /// Human-readable tier label.
    pub label: String,
    /// Ledger sequence of the change.
    pub ledger: u32,
}

/// Payload for the `rebate` event emitted by `compute_effective_fee`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventFeeRebateComputed {
    /// Anchor the fee was computed for.
    pub anchor: Address,
    /// Fee before the rebate.
    pub base_fee: i128,
    /// Rebate applied, in basis points.
    pub rebate_bps: u32,
    /// Fee after the rebate.
    pub effective_fee: i128,
    /// Ledger sequence of the computation.
    pub ledger: u32,
}

/// Payload for the `merged` event emitted by `merge_duplicate_transactions`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionMerged {
    /// Transaction that survives the merge.
    pub primary: String,
    /// Transaction folded into the primary.
    pub duplicate: String,
    /// Human-readable justification for the merge.
    pub reason: String,
    /// Admin that authorized the merge.
    pub caller: Address,
    /// Ledger sequence of the merge.
    pub ledger: u32,
}

/// Payload for the `retry` event emitted by `retry_transaction`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionRetried {
    /// The retried transaction id.
    pub tx_id: String,
    /// Retry attempt this invocation performs.
    pub retry_count: u32,
    /// Address that triggered the retry.
    pub caller: Address,
    /// Ledger sequence of the retry.
    pub ledger: u32,
}

/// Payload for the `partial` event emitted on partial settlement.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventTransactionPartialSettled {
    /// The partially settled transaction id.
    pub tx_id: String,
    /// Amount settled by this invocation.
    pub settled_amount: i128,
    /// Ledger sequence of the settlement.
    pub ledger: u32,
}

/// Payload for the `fwd` event emitted strictly last by
/// `set_forwarding_route`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EventForwardingIntent {
    /// Transaction the forwarding route was set for.
    pub tx_id: String,
    /// Phase the transaction is forwarded to.
    pub route: u64,
    /// Address that set the route.
    pub caller: Address,
    /// Ledger sequence of the change.
    pub ledger: u32,
}

// ─── Free emit helpers ───────────────────────────────────────────────────────
//
// Each helper publishes `(TOPIC_NAMESPACE, topic)` with the typed payload.
// They exist so the entry points in `src/lib.rs` (and the trait methods
// documented by issue #626) share one publication site per event.

fn ledger(env: &Env) -> u32 {
    env.ledger().sequence()
}

/// Emit the `init` event.
pub fn emit_initialised(env: &Env, admin: &Address, relay_signer: &Address) {
    let payload = EventInitialised {
        admin: admin.clone(),
        relay_signer: relay_signer.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_INIT), payload);
}

/// Emit the `reg` event for a newly registered transaction.
pub fn emit_transaction_registered(
    env: &Env,
    tx_id: &String,
    stellar_account: &String,
    amount: i128,
    asset_code: &String,
    anchor_transaction_id: &String,
) {
    let payload = EventTransactionRegistered {
        tx_id: tx_id.clone(),
        stellar_account: stellar_account.clone(),
        amount,
        asset_code: asset_code.clone(),
        anchor_transaction_id: anchor_transaction_id.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_REG), payload);
}

/// Emit the `status` event for a lifecycle transition.
pub fn emit_status_changed(
    env: &Env,
    tx_id: &String,
    old_status: TransactionStatus,
    new_status: TransactionStatus,
) {
    let payload = EventStatusChanged {
        tx_id: tx_id.clone(),
        old_status,
        new_status,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_STATUS), payload);
}

/// Emit the `done` event for a completed transaction.
pub fn emit_transaction_completed(env: &Env, tx_id: &String, stellar_tx_hash: &String) {
    let payload = EventTransactionCompleted {
        tx_id: tx_id.clone(),
        stellar_tx_hash: stellar_tx_hash.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_DONE), payload);
}

/// Emit the `fail` event for a failed transaction.
pub fn emit_transaction_failed(env: &Env, tx_id: &String, reason: &String) {
    let payload = EventTransactionFailed {
        tx_id: tx_id.clone(),
        reason: reason.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_FAIL), payload);
}

/// Emit the `cancel` event for a cancelled transaction.
pub fn emit_transaction_cancelled(env: &Env, tx_id: &String, reason: &String) {
    let payload = EventTransactionCancelled {
        tx_id: tx_id.clone(),
        reason: reason.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_CANCEL), payload);
}

/// Emit the `propose` event for an admin transfer proposal.
pub fn emit_admin_transfer_proposed(env: &Env, current_admin: &Address, proposed_admin: &Address) {
    let payload = EventAdminTransferProposed {
        current_admin: current_admin.clone(),
        proposed_admin: proposed_admin.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_PROPOSE), payload);
}

/// Emit the `admin` event for an accepted admin transfer.
pub fn emit_admin_transferred(env: &Env, old_admin: &Address, new_admin: &Address) {
    let payload = EventAdminTransferred {
        old_admin: old_admin.clone(),
        new_admin: new_admin.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_ADMIN), payload);
}

/// Emit the `relay` event for a relay-signer rotation.
pub fn emit_relay_signer_rotated(env: &Env, old_signer: &Address, new_signer: &Address) {
    let payload = EventRelaySignerRotated {
        old_signer: old_signer.clone(),
        new_signer: new_signer.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_RELAY), payload);
}

/// Emit the `rs_add` event for a signer appended to the N-of-M set.
pub fn emit_relay_signer_added(env: &Env, admin: &Address, signer: &Address) {
    let payload = EventRelaySignerAdded {
        admin: admin.clone(),
        signer: signer.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_RELAY_SIGNER_ADDED), payload);
}

/// Emit the `rs_rm` event for a signer removed from the N-of-M set.
pub fn emit_relay_signer_removed(env: &Env, admin: &Address, signer: &Address) {
    let payload = EventRelaySignerRemoved {
        admin: admin.clone(),
        signer: signer.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_RELAY_SIGNER_REMOVED), payload);
}

/// Emit the `rs_prop` event for a timelocked relay-signer rotation proposal.
pub fn emit_relay_signer_change_proposed(
    env: &Env,
    admin: &Address,
    pending_signer: &Address,
    eta_ledger: u32,
) {
    let payload = EventRelaySignerChangeProposed {
        admin: admin.clone(),
        pending_signer: pending_signer.clone(),
        eta_ledger,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_RELAY_SIGNER_PROPOSED), payload);
}

/// Emit the `rs_canc` event for a cancelled relay-signer rotation.
pub fn emit_relay_signer_change_cancelled(env: &Env, admin: &Address) {
    let payload = EventRelaySignerChangeCancelled {
        admin: admin.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_RELAY_SIGNER_CANCELLED), payload);
}

/// Emit the `pause` event for a pause-state toggle.
pub fn emit_pause_toggled(env: &Env, paused: bool, admin: &Address) {
    let payload = EventPauseToggled {
        paused,
        admin: admin.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_PAUSE), payload);
}

/// Emit the `upgrade` event for a successful in-place WASM swap.
pub fn emit_contract_upgraded(
    env: &Env,
    admin: &Address,
    new_wasm_hash: &BytesN<32>,
    schema_version: u32,
) {
    let payload = EventContractUpgraded {
        admin: admin.clone(),
        new_wasm_hash: new_wasm_hash.clone(),
        ledger: ledger(env),
        schema_version,
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UPGRADE), payload);
}

/// Emit the `up_prop` event for a timelocked upgrade proposal.
pub fn emit_upgrade_proposed(
    env: &Env,
    admin: &Address,
    wasm_hash: &BytesN<32>,
    schema_version: u32,
    eta_ledger: u32,
) {
    let payload = EventUpgradeProposed {
        admin: admin.clone(),
        wasm_hash: wasm_hash.clone(),
        schema_version,
        eta_ledger,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UPGRADE_PROPOSED), payload);
}

/// Emit the `up_can` event for a cancelled upgrade proposal.
pub fn emit_upgrade_cancelled(env: &Env, admin: &Address, wasm_hash: &BytesN<32>) {
    let payload = EventUpgradeCancelled {
        admin: admin.clone(),
        wasm_hash: wasm_hash.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UPGRADE_CANCELLED), payload);
}

/// Emit the `up_fin` event for a finalized timelocked upgrade.
pub fn emit_upgrade_finalized(
    env: &Env,
    admin: &Address,
    wasm_hash: &BytesN<32>,
    schema_version: u32,
) {
    let payload = EventUpgradeFinalized {
        admin: admin.clone(),
        wasm_hash: wasm_hash.clone(),
        schema_version,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UPGRADE_FINALIZED), payload);
}

/// Emit the `rollback` event for a successful upgrade rollback (#627).
///
/// Emitted by `rollback_upgrade` after the previous WASM hash and schema
/// version have been restored, mirroring the terminal-event position the
/// other upgrade-lifecycle events occupy (`up_fin` for finalization).
pub fn emit_upgrade_rolled_back(
    env: &Env,
    admin: &Address,
    restored_wasm_hash: &BytesN<32>,
    schema_version: u32,
) {
    let payload = EventUpgradeRolledBack {
        admin: admin.clone(),
        restored_wasm_hash: restored_wasm_hash.clone(),
        schema_version,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UPGRADE_ROLLBACK), payload);
}

/// Emit the `migrate` event for a executed migration routine.
pub fn emit_migration_executed(env: &Env, migration_id: u32, caller: &Address) {
    let payload = EventMigrationExecuted {
        migration_id,
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_MIGRATE), payload);
}

/// Emit the `chk_pass` event for a passing post-upgrade self-check.
pub fn emit_upgrade_self_check_passed(env: &Env, schema_version: u32) {
    let payload = EventUpgradeSelfCheckPassed {
        schema_version,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_SELF_CHECK_PASSED), payload);
}

/// Emit the `chk_fail` event for a failing post-upgrade self-check.
pub fn emit_upgrade_self_check_failed(env: &Env, schema_version: u32) {
    let payload = EventUpgradeSelfCheckFailed {
        schema_version,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_SELF_CHECK_FAILED), payload);
}

/// Emit the `fee` event for an accrued completion fee.
pub fn emit_fee_accrued(
    env: &Env,
    tx_id: &String,
    fee_amount: i128,
    treasury_balance: i128,
) {
    let payload = EventFeeAccrued {
        tx_id: tx_id.clone(),
        fee_amount,
        treasury_balance,
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_FEE), payload);
}

/// Emit the `wprop` event for a proposed treasury withdrawal.
pub fn emit_withdrawal_proposed(
    env: &Env,
    proposed_by: &Address,
    amount: i128,
    destination: &Address,
) {
    let payload = EventWithdrawalProposed {
        proposed_by: proposed_by.clone(),
        amount,
        destination: destination.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_WITHDRAWAL_PROPOSED), payload);
}

/// Emit the `wexec` event for an executed treasury withdrawal.
pub fn emit_withdrawal_executed(
    env: &Env,
    authorized_by: &Address,
    amount: i128,
    destination: &Address,
    treasury_balance: i128,
) {
    let payload = EventWithdrawalExecuted {
        authorized_by: authorized_by.clone(),
        amount,
        destination: destination.clone(),
        treasury_balance,
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_WITHDRAWAL_EXECUTED), payload);
}

/// Emit the `batch` summary event for a processed ingestion batch.
pub fn emit_batch_processed(
    env: &Env,
    caller: &Address,
    batch_size: u32,
    first_tx_id: &String,
    last_tx_id: &String,
) {
    let payload = EventBatchProcessed {
        caller: caller.clone(),
        batch_size,
        first_tx_id: first_tx_id.clone(),
        last_tx_id: last_tx_id.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_BATCH), payload);
}

/// Emit the `dispute` event for a raised dispute.
pub fn emit_dispute_raised(env: &Env, tx_id: &String, reason: &String, caller: &Address) {
    let payload = EventDisputeRaised {
        tx_id: tx_id.clone(),
        reason: reason.clone(),
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_DISPUTE_RAISED), payload);
}

/// Emit the `dsprslvd` event for a resolved dispute.
pub fn emit_dispute_resolved(env: &Env, tx_id: &String, upheld: bool, caller: &Address) {
    let payload = EventDisputeResolved {
        tx_id: tx_id.clone(),
        upheld,
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_DISPUTE_RESOLVED), payload);
}

/// Emit the `param` event for a param-registry mutation.
pub fn emit_param_set(env: &Env, admin: &Address, name: &String, value: i128) {
    let payload = EventParamSet {
        admin: admin.clone(),
        name: name.clone(),
        value,
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_PARAM), payload);
}

/// Emit the `bonded` event for a collateral bond or top-up.
pub fn emit_collateral_bonded(env: &Env, signer: &Address, amount: i128, total: i128) {
    let payload = EventCollateralBonded {
        signer: signer.clone(),
        amount,
        total,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_COLLATERAL_BONDED), payload);
}

/// Emit the `unbondrq` event for a pending unbond request.
pub fn emit_collateral_unbond_requested(
    env: &Env,
    signer: &Address,
    amount: i128,
    claimable_at_ledger: u32,
) {
    let payload = EventCollateralUnbondRequested {
        signer: signer.clone(),
        amount,
        claimable_at_ledger,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_COLLATERAL_UNBOND_REQUESTED), payload);
}

/// Emit the `unbondcl` event for a claimed unbond.
pub fn emit_unbond_claimed(env: &Env, signer: &Address, amount: i128) {
    let payload = EventUnbondClaimed {
        signer: signer.clone(),
        amount,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_UNBOND_CLAIMED), payload);
}

/// Emit the `slashed` event for a slashed signer.
pub fn emit_signer_slashed(
    env: &Env,
    signer: &Address,
    caller: &Address,
    evidence_tx_id: &String,
    slashed_amount: i128,
    remaining_bond: i128,
) {
    let payload = EventSignerSlashed {
        signer: signer.clone(),
        caller: caller.clone(),
        evidence_tx_id: evidence_tx_id.clone(),
        slashed_amount,
        remaining_bond,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_SIGNER_SLASHED), payload);
}

/// Emit the `tierset` event for an anchor-tier mutation.
pub fn emit_anchor_tier_set(
    env: &Env,
    admin: &Address,
    anchor: &Address,
    rebate_bps: u32,
    label: &String,
) {
    let payload = EventAnchorTierSet {
        admin: admin.clone(),
        anchor: anchor.clone(),
        rebate_bps,
        label: label.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_ANCHOR_TIER_SET), payload);
}

/// Emit the `rebate` event for a computed effective fee.
pub fn emit_fee_rebate_computed(
    env: &Env,
    anchor: &Address,
    base_fee: i128,
    rebate_bps: u32,
    effective_fee: i128,
) {
    let payload = EventFeeRebateComputed {
        anchor: anchor.clone(),
        base_fee,
        rebate_bps,
        effective_fee,
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_FEE_REBATE_COMPUTED), payload);
}

/// Emit the `merged` event for a duplicate merge.
pub fn emit_transaction_merged(
    env: &Env,
    primary: &String,
    duplicate: &String,
    reason: &String,
    caller: &Address,
) {
    let payload = EventTransactionMerged {
        primary: primary.clone(),
        duplicate: duplicate.clone(),
        reason: reason.clone(),
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_MERGED), payload);
}

/// Emit the `retry` event for a transaction retry.
pub fn emit_transaction_retried(env: &Env, tx_id: &String, retry_count: u32, caller: &Address) {
    let payload = EventTransactionRetried {
        tx_id: tx_id.clone(),
        retry_count,
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_RETRY), payload);
}

/// Emit the `partial` event for a partial settlement.
pub fn emit_transaction_partial_settled(env: &Env, tx_id: &String, settled_amount: i128) {
    let payload = EventTransactionPartialSettled {
        tx_id: tx_id.clone(),
        settled_amount,
        ledger: ledger(env),
    };
    env.events().publish((TOPIC_NAMESPACE, TOPIC_PARTIAL), payload);
}

/// Emit the `fwd` forwarding-intent event.
///
/// Callers MUST invoke this only after every other event the surrounding
/// operation produces, to preserve the `route_emits_forwarding_intent_last`
/// ordering guarantee documented in `EVENTS.md` §6. When a route is cleared,
/// this helper must not be called at all.
pub fn emit_forwarding_intent(env: &Env, tx_id: &String, route: u64, caller: &Address) {
    let payload = EventForwardingIntent {
        tx_id: tx_id.clone(),
        route,
        caller: caller.clone(),
        ledger: ledger(env),
    };
    env.events()
        .publish((TOPIC_NAMESPACE, TOPIC_FORWARDING_INTENT), payload);
}

/// Emit the `status` event followed by the `done` event, in that exact order.
///
/// This is the guaranteed emission order for `complete_transaction`
/// (`Processing → Completed`): the `status` event is published first, then
/// the `done` event. Centralising the pair here makes every caller inherit
/// the ordering guarantee asserted by the ordering suite.
pub fn emit_status_then_done(
    env: &Env,
    tx_id: &String,
    old_status: TransactionStatus,
    new_status: TransactionStatus,
    stellar_tx_hash: &String,
) {
    emit_status_changed(env, tx_id, old_status, new_status);
    emit_transaction_completed(env, tx_id, stellar_tx_hash);
}

// ─── Emitter traits (issue #626) ──────────────────────────────────────────────

/// Contract of the contract's event emitters.
///
/// Every emitter the contract has is exposed as one method on this trait, so
/// entry points, benches and tests share a single documented surface instead
/// of ad-hoc `env.events().publish(...)` calls scattered through
/// `src/lib.rs`. The trait is implemented for [`soroban_sdk::Env`]; call the
/// methods as associated functions, e.g.
/// `EventEmitter::status_changed(&env, &tx_id, old, new)`. Method names match
/// the `emitter_fn` recorded for each event in
/// `event_conformance_manifest.toml`, which is the ground truth the
/// conformance suite compares against `src/events.rs` and `EVENTS.md`.
///
/// # Ordering guarantees
///
/// Each method publishes exactly one event and therefore makes no ordering
/// claim of its own. Ordering only becomes a guarantee where an entry point
/// emits several events; those guarantees are defined in `EVENTS.md` §6 and
/// are enforced at the call sites, not here. Two methods are the exception
/// because they exist to make an ordering rule impossible to get wrong:
/// [`EventEmitter::status_changed`] is the low-level `status` emitter, and
/// callers that must also emit `done`, `fail` or `cancel` for the same
/// transaction are required to publish `status` first; the paired helper
/// [`ContractEventEmitter::emit_status_then_done`] encodes the
/// `complete_transaction` rule ("`status` then `done`", then the trailing
/// `fee` event when one accrues) in one place so every caller inherits it.
/// `set_forwarding_route` must emit its `fwd` event strictly last, and must
/// not emit one at all when a route is cleared.
///
/// # Idempotency semantics
///
/// Emitters are **not** idempotent: calling one twice publishes two ledger
/// events. The contract relies on that never happening by construction —
/// every emitter is called from a success path exactly once, after the durable
/// state change it reports has been persisted, and re-invocations that the
/// contract treats as no-ops (an idempotent `register_callback` replay, a
/// repeated `pause`) either emit nothing or emit once per accepted state
/// change. Consumers must therefore treat an emitted event as "this happened
/// at least once", never as "exactly once per anchor callback", and must use
/// the payload (for example the `ledger` stamp and the surviving `tx_id`) to
/// deduplicate. See `docs/event-consumer-guide.md` §2 and
/// `docs/event-finality.md` for the polling-side contract.
///
/// # Failure behaviour
///
/// `env.events().publish(...)` does not fail and does not mutate contract
/// state, so these methods return `()` and cannot strand a half-applied
/// change: the caller performs its storage writes first and publishes after
/// them, so a failed invocation aborts before any event of that invocation is
/// observable. Callers therefore need no error handling around emission; what
/// they must handle is the absence of an event — an invocation that fails
/// emits nothing for the failed branch, so consumers reconcile from ledger
/// state (`get_transaction`, `treasury_balance`, …) rather than waiting for
/// an event that a rolled-back call would have published. Because Stellar has
/// no reorgs, an event observed in a closed ledger is final; nothing here can
/// un-emit it.
pub trait EventEmitter {
    /// Emit the `init` event (topic `init`) published exactly once by
    /// `initialize`.
    fn initialised(env: &Self, admin: &Address, relay_signer: &Address);

    /// Emit the `reg` event (topic `reg`) for the first durable write of a
    /// transaction; idempotent replays emit nothing.
    fn transaction_registered(
        env: &Self,
        tx_id: &String,
        stellar_account: &String,
        amount: i128,
        asset_code: &String,
        anchor_transaction_id: &String,
    );

    /// Emit the `status` event (topic `status`) for a lifecycle transition.
    ///
    /// Ordering: when the same invocation also emits `done`, `fail`,
    /// `cancel`, `retry` or `merged`, this event is published first.
    fn status_changed(
        env: &Self,
        tx_id: &String,
        old_status: TransactionStatus,
        new_status: TransactionStatus,
    );

    /// Emit the `done` event (topic `done`) for a completed transaction.
    ///
    /// Ordering: published after the `status` event of the same completion,
    /// and before the trailing `fee` event when a fee accrues.
    fn transaction_completed(env: &Self, tx_id: &String, stellar_tx_hash: &String);

    /// Emit the `fail` event (topic `fail`) for an anchor-side failure.
    ///
    /// Ordering: published after the `status` event of the same invocation.
    /// `fail` means the anchor genuinely failed and is deliberately distinct
    /// from `cancel`.
    fn transaction_failed(env: &Self, tx_id: &String, reason: &String);

    /// Emit the `cancel` event (topic `cancel`) for an operator-side stop.
    ///
    /// Ordering: published after the `status` event of the same invocation.
    fn transaction_cancelled(env: &Self, tx_id: &String, reason: &String);

    /// Emit the `merged` event (topic `merged`) for a duplicate merge.
    ///
    /// Ordering: published after the `status` event that retires the
    /// duplicate record.
    fn transaction_merged(
        env: &Self,
        primary: &String,
        duplicate: &String,
        reason: &String,
        caller: &Address,
    );

    /// Emit the `retry` event (topic `retry`) for a reopened transaction.
    ///
    /// Ordering: published after the `status` event of the same invocation.
    fn transaction_retried(env: &Self, tx_id: &String, retry_count: u32, caller: &Address);

    /// Emit the `partial` event (topic `partial`) for a partial settlement.
    fn transaction_partially_settled(env: &Self, tx_id: &String, settled_amount: i128);

    /// Emit the `fwd` forwarding-intent event (topic `fwd`).
    ///
    /// Ordering: this is the strictly-last event of `set_forwarding_route`;
    /// clearing a route emits no event at all.
    fn forwarding_intent(env: &Self, tx_id: &String, route: u64, caller: &Address);

    /// Emit the `propose` event (topic `propose`) for an admin transfer
    /// proposal.
    fn admin_transfer_proposed(env: &Self, current_admin: &Address, proposed_admin: &Address);

    /// Emit the `admin` event (topic `admin`) for an accepted transfer.
    fn admin_transferred(env: &Self, old_admin: &Address, new_admin: &Address);

    /// Emit the `relay` event (topic `relay`) for a relay-signer rotation.
    fn relay_signer_rotated(env: &Self, old_signer: &Address, new_signer: &Address);

    /// Emit the `rs_add` event for a signer appended to the N-of-M set.
    fn relay_signer_added(env: &Self, admin: &Address, signer: &Address);

    /// Emit the `rs_rm` event for a signer removed from the N-of-M set.
    fn relay_signer_removed(env: &Self, admin: &Address, signer: &Address);

    /// Emit the `rs_prop` event for a timelocked rotation proposal.
    fn relay_signer_change_proposed(
        env: &Self,
        admin: &Address,
        pending_signer: &Address,
        eta_ledger: u32,
    );

    /// Emit the `rs_canc` event for a cancelled rotation proposal.
    fn relay_signer_change_cancelled(env: &Self, admin: &Address);

    /// Emit the `pause` event (topic `pause`) for a pause-state toggle.
    ///
    /// Idempotency: re-pausing an already paused contract is a documented
    /// no-op success that still emits, so consumers key on the `paused`
    /// payload field rather than on event presence.
    fn pause_toggled(env: &Self, paused: bool, admin: &Address);

    /// Emit the `upgrade` event (topic `upgrade`) for an applied WASM swap.
    ///
    /// Ordering: only published after the swap succeeded, and after the
    /// `migrate` event when the upgrade also ran a migration.
    fn contract_upgraded(env: &Self, admin: &Address, new_wasm_hash: &BytesN<32>, schema_version: u32);

    /// Emit the `up_prop` event for a timelocked upgrade proposal.
    fn upgrade_proposed(
        env: &Self,
        admin: &Address,
        wasm_hash: &BytesN<32>,
        schema_version: u32,
        eta_ledger: u32,
    );

    /// Emit the `up_can` event for a cancelled upgrade proposal.
    fn upgrade_cancelled(env: &Self, admin: &Address, wasm_hash: &BytesN<32>);

    /// Emit the `up_fin` event for a finalized upgrade.
    ///
    /// Ordering: terminal event of the timelocked upgrade flow; published
    /// strictly after any preceding upgrade event of the same invocation.
    fn upgrade_finalized(env: &Self, admin: &Address, wasm_hash: &BytesN<32>, schema_version: u32);

    /// Emit the `rollback` event (topic `rollback`) for a successful
    /// rollback (#627).
    ///
    /// Ordering: terminal event of the rollback path and the only event that
    /// path emits on success; published after the previous WASM hash and
    /// schema version have been restored. A refused rollback (empty history,
    /// migrated upgrade) emits nothing because the invocation aborts first.
    fn upgrade_rolled_back(
        env: &Self,
        admin: &Address,
        restored_wasm_hash: &BytesN<32>,
        schema_version: u32,
    );

    /// Emit the `migrate` event (topic `migrate`) for an executed migration
    /// routine.
    ///
    /// Ordering: published before the WASM swap and its `upgrade` event; a
    /// failed migration aborts the invocation so neither event appears.
    fn migration_executed(env: &Self, migration_id: u32, caller: &Address);

    /// Emit the `chk_pass` event for a passing post-upgrade self-check.
    ///
    /// Exactly one of `upgrade_self_check_passed` /
    /// `upgrade_self_check_failed` is emitted per check run.
    fn upgrade_self_check_passed(env: &Self, schema_version: u32);

    /// Emit the `chk_fail` event for a failing post-upgrade self-check.
    ///
    /// Alert-worthy: consumers should page on this topic. A failing check
    /// also fails the invocation that runs it, so the `chk_fail` event of a
    /// rolled-back call is diagnostic only; reconcile from ledger state.
    fn upgrade_self_check_failed(env: &Self, schema_version: u32);

    /// Emit the `fee` event (topic `fee`) for an accrued completion fee.
    ///
    /// Ordering: published after the `done` event of the same completion.
    fn fee_accrued(env: &Self, tx_id: &String, fee_amount: i128, treasury_balance: i128);

    /// Emit the `wprop` event for a proposed treasury withdrawal.
    fn withdrawal_proposed(env: &Self, proposed_by: &Address, amount: i128, destination: &Address);

    /// Emit the `wexec` event for an executed treasury withdrawal.
    ///
    /// Ordering: published only after the treasury balance was debited.
    fn withdrawal_executed(
        env: &Self,
        authorized_by: &Address,
        amount: i128,
        destination: &Address,
        treasury_balance: i128,
    );

    /// Emit the `batch` summary event for a processed ingestion batch.
    ///
    /// Ordering: terminal summary event; published strictly after every
    /// per-item `reg` event, which themselves follow input order.
    fn batch_processed(
        env: &Self,
        caller: &Address,
        batch_size: u32,
        first_tx_id: &String,
        last_tx_id: &String,
    );

    /// Emit the `dispute` event (topic `dispute`) for a raised dispute.
    fn dispute_raised(env: &Self, tx_id: &String, reason: &String, caller: &Address);

    /// Emit the `dsprslvd` event for a resolved dispute.
    ///
    /// Ordering: published after the `dispute` event for the same dispute.
    fn dispute_resolved(env: &Self, tx_id: &String, upheld: bool, caller: &Address);

    /// Emit the `param` event (topic `param`) for a param-registry mutation.
    fn param_set(env: &Self, admin: &Address, name: &String, value: i128);

    /// Emit the `bonded` event for a collateral bond or top-up.
    fn collateral_bonded(env: &Self, signer: &Address, amount: i128, total: i128);

    /// Emit the `unbondrq` event for a pending unbond request.
    fn collateral_unbond_requested(
        env: &Self,
        signer: &Address,
        amount: i128,
        claimable_at_ledger: u32,
    );

    /// Emit the `unbondcl` event for a claimed unbond.
    fn unbond_claimed(env: &Self, signer: &Address, amount: i128);

    /// Emit the `slashed` event for a slashed signer.
    fn signer_slashed(
        env: &Self,
        signer: &Address,
        caller: &Address,
        evidence_tx_id: &String,
        slashed_amount: i128,
        remaining_bond: i128,
    );

    /// Emit the `tierset` event for an anchor-tier mutation.
    fn anchor_tier_set(env: &Self, admin: &Address, anchor: &Address, rebate_bps: u32, label: &String);

    /// Emit the `rebate` event for a computed effective fee.
    fn fee_rebate_computed(
        env: &Self,
        anchor: &Address,
        base_fee: i128,
        rebate_bps: u32,
        effective_fee: i128,
    );
}

/// Contract-facing emitter surface.
///
/// This is the blanket impl layer the contract's entry points program against:
/// any type that implements [`EventEmitter`] (in this crate, the
/// [`soroban_sdk::Env`] the entry point already holds) also implements
/// `ContractEventEmitter`, so contract code can call the emitters through
/// this trait without naming a concrete receiver type. It inherits every
/// single-event emitter from [`EventEmitter`] unchanged and adds the few
/// multi-event compositions whose ordering is itself part of the contract:
///
/// * [`ContractEventEmitter::emit_status_then_done`] — the
///   `complete_transaction` rule "`status` then `done`".
/// * [`ContractEventEmitter::emit_status_then_fail`] and
///   [`ContractEventEmitter::emit_status_then_cancel`] — the same
///   status-first rule for the two terminal branches.
///
/// Semantics are identical to [`EventEmitter`]'s: publication never fails,
/// emitters are not idempotent and are called exactly once per accepted state
/// change, and ordering claims beyond the compositions listed here are
/// defined in `EVENTS.md` §6 rather than invented per call site.
pub trait ContractEventEmitter: EventEmitter {
    /// Publish the `status` event followed by the `done` event, in that
    /// order, for `complete_transaction`.
    ///
    /// This is the documented `status`-then-`done` guarantee of
    /// `EVENTS.md` §6, centralized so every completion path inherits it. The
    /// trailing `fee` event of an accruing completion is published by the
    /// caller after this composition returns.
    fn emit_status_then_done(
        env: &Self,
        tx_id: &String,
        old_status: TransactionStatus,
        new_status: TransactionStatus,
        stellar_tx_hash: &String,
    ) {
        EventEmitter::status_changed(env, tx_id, old_status, new_status);
        EventEmitter::transaction_completed(env, tx_id, stellar_tx_hash);
    }

    /// Publish the `status` event followed by the `fail` event.
    fn emit_status_then_fail(
        env: &Self,
        tx_id: &String,
        old_status: TransactionStatus,
        new_status: TransactionStatus,
        reason: &String,
    ) {
        EventEmitter::status_changed(env, tx_id, old_status, new_status);
        EventEmitter::transaction_failed(env, tx_id, reason);
    }

    /// Publish the `status` event followed by the `cancel` event.
    fn emit_status_then_cancel(
        env: &Self,
        tx_id: &String,
        old_status: TransactionStatus,
        new_status: TransactionStatus,
        reason: &String,
    ) {
        EventEmitter::status_changed(env, tx_id, old_status, new_status);
        EventEmitter::transaction_cancelled(env, tx_id, reason);
    }
}

impl EventEmitter for Env {
    fn initialised(env: &Self, admin: &Address, relay_signer: &Address) {
        emit_initialised(env, admin, relay_signer);
    }

    fn transaction_registered(
        env: &Self,
        tx_id: &String,
        stellar_account: &String,
        amount: i128,
        asset_code: &String,
        anchor_transaction_id: &String,
    ) {
        emit_transaction_registered(
            env,
            tx_id,
            stellar_account,
            amount,
            asset_code,
            anchor_transaction_id,
        );
    }

    fn status_changed(
        env: &Self,
        tx_id: &String,
        old_status: TransactionStatus,
        new_status: TransactionStatus,
    ) {
        emit_status_changed(env, tx_id, old_status, new_status);
    }

    fn transaction_completed(env: &Self, tx_id: &String, stellar_tx_hash: &String) {
        emit_transaction_completed(env, tx_id, stellar_tx_hash);
    }

    fn transaction_failed(env: &Self, tx_id: &String, reason: &String) {
        emit_transaction_failed(env, tx_id, reason);
    }

    fn transaction_cancelled(env: &Self, tx_id: &String, reason: &String) {
        emit_transaction_cancelled(env, tx_id, reason);
    }

    fn transaction_merged(
        env: &Self,
        primary: &String,
        duplicate: &String,
        reason: &String,
        caller: &Address,
    ) {
        emit_transaction_merged(env, primary, duplicate, reason, caller);
    }

    fn transaction_retried(env: &Self, tx_id: &String, retry_count: u32, caller: &Address) {
        emit_transaction_retried(env, tx_id, retry_count, caller);
    }

    fn transaction_partially_settled(env: &Self, tx_id: &String, settled_amount: i128) {
        emit_transaction_partial_settled(env, tx_id, settled_amount);
    }

    fn forwarding_intent(env: &Self, tx_id: &String, route: u64, caller: &Address) {
        emit_forwarding_intent(env, tx_id, route, caller);
    }

    fn admin_transfer_proposed(env: &Self, current_admin: &Address, proposed_admin: &Address) {
        emit_admin_transfer_proposed(env, current_admin, proposed_admin);
    }

    fn admin_transferred(env: &Self, old_admin: &Address, new_admin: &Address) {
        emit_admin_transferred(env, old_admin, new_admin);
    }

    fn relay_signer_rotated(env: &Self, old_signer: &Address, new_signer: &Address) {
        emit_relay_signer_rotated(env, old_signer, new_signer);
    }

    fn relay_signer_added(env: &Self, admin: &Address, signer: &Address) {
        emit_relay_signer_added(env, admin, signer);
    }

    fn relay_signer_removed(env: &Self, admin: &Address, signer: &Address) {
        emit_relay_signer_removed(env, admin, signer);
    }

    fn relay_signer_change_proposed(
        env: &Self,
        admin: &Address,
        pending_signer: &Address,
        eta_ledger: u32,
    ) {
        emit_relay_signer_change_proposed(env, admin, pending_signer, eta_ledger);
    }

    fn relay_signer_change_cancelled(env: &Self, admin: &Address) {
        emit_relay_signer_change_cancelled(env, admin);
    }

    fn pause_toggled(env: &Self, paused: bool, admin: &Address) {
        emit_pause_toggled(env, paused, admin);
    }

    fn contract_upgraded(
        env: &Self,
        admin: &Address,
        new_wasm_hash: &BytesN<32>,
        schema_version: u32,
    ) {
        emit_contract_upgraded(env, admin, new_wasm_hash, schema_version);
    }

    fn upgrade_proposed(
        env: &Self,
        admin: &Address,
        wasm_hash: &BytesN<32>,
        schema_version: u32,
        eta_ledger: u32,
    ) {
        emit_upgrade_proposed(env, admin, wasm_hash, schema_version, eta_ledger);
    }

    fn upgrade_cancelled(env: &Self, admin: &Address, wasm_hash: &BytesN<32>) {
        emit_upgrade_cancelled(env, admin, wasm_hash);
    }

    fn upgrade_finalized(
        env: &Self,
        admin: &Address,
        wasm_hash: &BytesN<32>,
        schema_version: u32,
    ) {
        emit_upgrade_finalized(env, admin, wasm_hash, schema_version);
    }

    fn upgrade_rolled_back(
        env: &Self,
        admin: &Address,
        restored_wasm_hash: &BytesN<32>,
        schema_version: u32,
    ) {
        emit_upgrade_rolled_back(env, admin, restored_wasm_hash, schema_version);
    }

    fn migration_executed(env: &Self, migration_id: u32, caller: &Address) {
        emit_migration_executed(env, migration_id, caller);
    }

    fn upgrade_self_check_passed(env: &Self, schema_version: u32) {
        emit_upgrade_self_check_passed(env, schema_version);
    }

    fn upgrade_self_check_failed(env: &Self, schema_version: u32) {
        emit_upgrade_self_check_failed(env, schema_version);
    }

    fn fee_accrued(env: &Self, tx_id: &String, fee_amount: i128, treasury_balance: i128) {
        emit_fee_accrued(env, tx_id, fee_amount, treasury_balance);
    }

    fn withdrawal_proposed(env: &Self, proposed_by: &Address, amount: i128, destination: &Address) {
        emit_withdrawal_proposed(env, proposed_by, amount, destination);
    }

    fn withdrawal_executed(
        env: &Self,
        authorized_by: &Address,
        amount: i128,
        destination: &Address,
        treasury_balance: i128,
    ) {
        emit_withdrawal_executed(env, authorized_by, amount, destination, treasury_balance);
    }

    fn batch_processed(
        env: &Self,
        caller: &Address,
        batch_size: u32,
        first_tx_id: &String,
        last_tx_id: &String,
    ) {
        emit_batch_processed(env, caller, batch_size, first_tx_id, last_tx_id);
    }

    fn dispute_raised(env: &Self, tx_id: &String, reason: &String, caller: &Address) {
        emit_dispute_raised(env, tx_id, reason, caller);
    }

    fn dispute_resolved(env: &Self, tx_id: &String, upheld: bool, caller: &Address) {
        emit_dispute_resolved(env, tx_id, upheld, caller);
    }

    fn param_set(env: &Self, admin: &Address, name: &String, value: i128) {
        emit_param_set(env, admin, name, value);
    }

    fn collateral_bonded(env: &Self, signer: &Address, amount: i128, total: i128) {
        emit_collateral_bonded(env, signer, amount, total);
    }

    fn collateral_unbond_requested(
        env: &Self,
        signer: &Address,
        amount: i128,
        claimable_at_ledger: u32,
    ) {
        emit_collateral_unbond_requested(env, signer, amount, claimable_at_ledger);
    }

    fn unbond_claimed(env: &Self, signer: &Address, amount: i128) {
        emit_unbond_claimed(env, signer, amount);
    }

    fn signer_slashed(
        env: &Self,
        signer: &Address,
        caller: &Address,
        evidence_tx_id: &String,
        slashed_amount: i128,
        remaining_bond: i128,
    ) {
        emit_signer_slashed(
            env,
            signer,
            caller,
            evidence_tx_id,
            slashed_amount,
            remaining_bond,
        );
    }

    fn anchor_tier_set(
        env: &Self,
        admin: &Address,
        anchor: &Address,
        rebate_bps: u32,
        label: &String,
    ) {
        emit_anchor_tier_set(env, admin, anchor, rebate_bps, label);
    }

    fn fee_rebate_computed(
        env: &Self,
        anchor: &Address,
        base_fee: i128,
        rebate_bps: u32,
        effective_fee: i128,
    ) {
        emit_fee_rebate_computed(env, anchor, base_fee, rebate_bps, effective_fee);
    }
}

impl<T: EventEmitter + ?Sized> ContractEventEmitter for T {}
