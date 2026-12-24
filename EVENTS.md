# Events

This document is the **locked event schema** for the contract. It is the single
source of truth for the events the contract emits, and it is checked against the
implementation by the automated conformance and snapshot suites (issues
#43/#44, #133). Any change to an emitted event — its topic, its field list, or
its emitting entry point — must be reflected here, in
`event_conformance_manifest.toml`, and in the committed fixtures under
`fixtures/event_snapshots/` in the same change, or the conformance check will
fail.

The schema is "locked" in the sense that it is authoritative and machine-checked:
it is not a wish list of events we would like to have. Rows in §2 fall into two
groups, and the group is stated per row:

* **Live** — the payload struct exists in `src/events.rs`, the emitter helper /
  trait method exists, and a `#[contractimpl]` entry point (or the documented
  self-check path) triggers it.
* **Tracked** — catalogued for schema stability but with **no working emitter
  today**; their restoration is tracked in #199. These rows carry no payload
  fields and must not be consumed as a guarantee.

## 1. Conventions

- **Topic** — `topics[1]` of the published event. `topics[0]` is always the
  namespace symbol `synapse`, so off-chain consumers filter on
  `topics[0] == "synapse"` and dispatch on `topics[1]`. Topics are short, stable
  identifiers; they are part of the public ABI and must not be renamed without a
  coordinated off-chain migration.
- **Fields** — the `#[contracttype]` payload struct for the event, listed in
  declaration order with the field name and its Soroban type. Field order is
  significant: it is the serialization order of the payload. Every payload also
  carries a trailing `ledger: u32` field stamping the emission ledger sequence;
  additive changes must keep new fields trailing.
- **Emitter** — the `#[contractimpl]` entry point that publishes the event.
- **Ordering** — where a single entry point publishes more than one event, the
  guaranteed emission order is stated explicitly (§6). Off-chain consumers may
  rely on this ordering.
- **Idempotency** — event publication is append-only and never fails; emitters
  are called exactly once per successful state change. An idempotent replay (for
  example of `register_callback`) emits nothing. Consumers must treat payloads
  as notification, not as the source of truth; `docs/event-finality.md` defines
  the polling and cursor-recovery contract.

## 2. Event catalogue

Rows are `[`struct`] | topic | fields | emitting entry point | ordering`. The
snapshot suite parses this table to derive the catalogued topic set, so the
topic column must stay the second column and every row must begin with
`| [`Event…`] |`.

| Struct | Topic | Fields (`#[contracttype]`, declaration order) | Emitting entry point | Guaranteed ordering |
| --- | --- | --- | --- | --- |
| [`EventInitialised`] | `init` | `admin: Address`, `relay_signer: Address`, `ledger: u32` | `initialize` | Emitted exactly once; the one-time-init guard prevents a second emission. |
| [`EventTransactionRegistered`] | `reg` | `tx_id: String`, `stellar_account: String`, `amount: i128`, `asset_code: String`, `anchor_transaction_id: String`, `ledger: u32` | `register_callback` | Emitted on first write only; an idempotent replay returns the original `tx_id` and emits nothing. |
| [`EventStatusChanged`] | `status` | `tx_id: String`, `old_status: TransactionStatus`, `new_status: TransactionStatus`, `ledger: u32` | `start_processing`, `complete_transaction`, `fail_transaction`, `cancel_transaction`, `retry_transaction`, `merge_duplicate_transactions` | Emitted **before** `done`, `fail`, `cancel` and `merged` in the entry points that also emit those events. |
| [`EventTransactionCompleted`] | `done` | `tx_id: String`, `stellar_tx_hash: String`, `ledger: u32` | `complete_transaction` | Emitted **after** `status` and **before** `fee` (when a fee accrues). |
| [`EventTransactionFailed`] | `fail` | `tx_id: String`, `reason: String`, `ledger: u32` | `fail_transaction` | Emitted **after** `status`. `fail` means the anchor genuinely failed; it is deliberately distinct from `cancel`. |
| [`EventTransactionCancelled`] | `cancel` | `tx_id: String`, `reason: String`, `ledger: u32` | `cancel_transaction` | Emitted **after** `status`. `cancel` means an operator decided to stop the transaction. |
| [`EventAdminTransferProposed`] | `propose` | `current_admin: Address`, `proposed_admin: Address`, `ledger: u32` | `propose_admin` | — |
| [`EventAdminTransferred`] | `admin` | `old_admin: Address`, `new_admin: Address`, `ledger: u32` | `accept_admin` | — |
| [`EventRelaySignerRotated`] | `relay` | `old_signer: Address`, `new_signer: Address`, `ledger: u32` | `set_relay_signer` | — |
| [`EventRelaySignerAdded`] | `rs_add` | `admin: Address`, `signer: Address`, `ledger: u32` | `add_relay_signer` | — |
| [`EventRelaySignerRemoved`] | `rs_rm` | `admin: Address`, `signer: Address`, `ledger: u32` | `remove_relay_signer` | — |
| [`EventRelaySignerChangeProposed`] | `rs_prop` | `admin: Address`, `pending_signer: Address`, `eta_ledger: u32`, `ledger: u32` | `propose_relay_signer` | — |
| [`EventRelaySignerChangeCancelled`] | `rs_canc` | `admin: Address`, `ledger: u32` | `cancel_relay_signer_change` | — |
| [`EventPauseToggled`] | `pause` | `paused: bool`, `admin: Address`, `ledger: u32` | `pause`, `unpause` | Re-pausing or re-unpausing is a documented no-op success and still emits, so consumers key on `paused`, not on event presence. |
| [`EventContractUpgraded`] | `upgrade` | `admin: Address`, `new_wasm_hash: BytesN<32>`, `ledger: u32`, `schema_version: u32` | `upgrade` | Emitted only after the WASM swap succeeded. |
| [`EventUpgradeProposed`] | `up_prop` | `admin: Address`, `wasm_hash: BytesN<32>`, `schema_version: u32`, `eta_ledger: u32`, `ledger: u32` | `propose_upgrade` | A second proposal replaces the pending one; each accepted proposal emits once. |
| [`EventUpgradeCancelled`] | `up_can` | `admin: Address`, `wasm_hash: BytesN<32>`, `ledger: u32` | `cancel_upgrade` | — |
| [`EventUpgradeFinalized`] | `up_fin` | `admin: Address`, `wasm_hash: BytesN<32>`, `schema_version: u32`, `ledger: u32` | `finalize_upgrade` | Terminal event of the timelocked upgrade flow: emitted strictly **after** any preceding upgrade event of the same invocation. |
| [`EventUpgradeRolledBack`] | `rollback` | `admin: Address`, `restored_wasm_hash: BytesN<32>`, `schema_version: u32`, `ledger: u32` | `rollback_upgrade` | Terminal event of the rollback path: the only event `rollback_upgrade` emits on success, published after the previous WASM hash and schema version have been restored. |
| [`EventMigrationExecuted`] | `migrate` | `migration_id: u32`, `caller: Address`, `ledger: u32` | `upgrade_and_migrate` | Emitted **before** the WASM swap and its `upgrade` event; a failed migration aborts the invocation so neither event is published. |
| [`EventUpgradeSelfCheckPassed`] | `chk_pass` | `schema_version: u32`, `ledger: u32` | post-upgrade self-check | Exactly one of `chk_pass` / `chk_fail` is emitted per self-check run. |
| [`EventUpgradeSelfCheckFailed`] | `chk_fail` | `schema_version: u32`, `ledger: u32` | post-upgrade self-check | Alert-worthy: a `chk_fail` event means the new WASM could not validate the state it replaced. |
| [`EventFeeAccrued`] | `fee` | `tx_id: String`, `fee_amount: i128`, `treasury_balance: i128`, `ledger: u32` | `complete_transaction` | Emitted **after** `done`; only when a non-zero `base_fee_bps` is configured. |
| [`EventWithdrawalProposed`] | `wprop` | `proposed_by: Address`, `amount: i128`, `destination: Address`, `ledger: u32` | `propose_withdrawal` | Replaces any previously pending proposal. |
| [`EventWithdrawalExecuted`] | `wexec` | `authorized_by: Address`, `amount: i128`, `destination: Address`, `treasury_balance: i128` | `authorize_withdrawal` | Emitted only after the treasury balance was debited. |
| [`EventBatchProcessed`] | `batch` | `caller: Address`, `batch_size: u32`, `first_tx_id: String`, `last_tx_id: String`, `ledger: u32` | `batch_register_callback` | Terminal summary event: emitted strictly **after** every per-item `reg` event, which themselves follow input order. |
| [`EventDisputeRaised`] | `dispute` | `tx_id: String`, `reason: String`, `caller: Address`, `ledger: u32` | `dispute_transaction` | Emitted **before** `dsprslvd` for the same dispute. |
| [`EventDisputeResolved`] | `dsprslvd` | `tx_id: String`, `upheld: bool`, `caller: Address`, `ledger: u32` | `resolve_dispute` | Emitted **after** `dispute`. |
| [`EventTransactionMerged`] | `merged` | `primary: String`, `duplicate: String`, `reason: String`, `caller: Address`, `ledger: u32` | `merge_duplicate_transactions` | Emitted **after** the `status` event that retires the duplicate. |
| [`EventTransactionRetried`] | `retry` | `tx_id: String`, `retry_count: u32`, `caller: Address`, `ledger: u32` | `retry_transaction` | Emitted **after** the `status` event reopening the transaction. |
| [`EventTransactionPartialSettled`] | `partial` | `tx_id: String`, `settled_amount: i128`, `ledger: u32` | partial-settlement path | — |
| [`EventForwardingIntent`] | `fwd` | `tx_id: String`, `route: u64`, `caller: Address`, `ledger: u32` | `set_forwarding_route` | Emitted strictly **last**; not emitted at all when a route is cleared. |
| [`EventPending`] | `uprop` | — (tracked) | — | Restoration tracked in #199. |
| [`EventExpiry`] | `expire` | — (tracked) | — | Restoration tracked in #199. |
| [`EventUpgradeQuorum`] | `uqset` | — (tracked) | — | Restoration tracked in #199. |
| [`EventSignerAttestation`] | `attest` | — (tracked) | — | Restoration tracked in #199. |
| [`EventAdminRenounced`] | `renounce` | — (tracked) | — | Restoration tracked in #199. |
| [`EventGuardianAdminRevoked`] | `guardian` | — (tracked) | — | Restoration tracked in #199; distinct from `propose`/`admin` so monitoring can tell an emergency revocation from a planned handoff. |
| [`EventAutoPaused`] | `apause` | — (tracked) | — | Restoration tracked in #199. |
| [`EventAutoUnpaused`] | `aunpause` | — (tracked) | — | Restoration tracked in #199. |
| Topic | Fields (`#[contracttype]`, declaration order) | Emitting entry point | Guaranteed ordering |
| --- | --- | --- | --- |
| `init` | `admin: Address`, `version: u32` | `initialize` | — |
| `reg` | `account: Address`, `role: u32` | `register` | — |
| `status` | `id: u64`, `status: u32` | `update_status`, `complete_transaction` | In `complete_transaction`: `status` is emitted **before** `done`. |
| `done` | `id: u64`, `result: Bytes` | `complete_transaction` | In `complete_transaction`: emitted **after** `status`. |
| `fail` | `id: u64`, `reason: Symbol` | `fail_transaction` | — |
| `propose` | `id: u64`, `proposer: Address`, `payload: Bytes` | `propose` | — |
| `admin` | `admin: Address`, `action: Symbol` | `set_admin` | — |
| `relay` | `id: u64`, `relayer: Address` | `relay` | — |
| `pause` | `paused: bool`, `by: Address` | `pause`, `unpause` | — |
| `upgrade` | `version: u32`, `by: Address` | `upgrade` | — |
| `batch_rej` | `batch_id: u64`, `error_code: u32` | `process_batch` | Emitted on the rejection path **before** `process_batch` returns the error; the success-path `batch` event shape is unchanged. |
| `batch_processed` | `batch_id: u64`, `processed: u32`, `failed: u32` | `emit_batch_processed` | — |

### Emitted but not yet catalogued (tracked)

The Wave 2 events below have working emitters and committed snapshot fixtures,
but no §2 row yet. They are enumerated by the snapshot suite's
`UNCATALOGUED_TOPICS` list, which fails when the set changes, so adding or
removing one is a deliberate, reviewed change:
> **Note on batch rejection (issue #554):** when `process_batch` rejects a batch
> entry mid-processing, it emits `batch_rej` carrying the batch identifier and
> the `ContractError` code (as `u32`) before returning the error, so off-chain
> consumers can observe the rejection and its cause. The success-path `batch`
> event is unchanged.
> **Note on `batch_processed` (issue #543):** the `batch_processed` payload is
> emitted by `emit_batch_processed` in `final_events.rs`. Its fields, in exact
> serialization order, are `batch_id: u64`, `processed: u32`, `failed: u32`.
> The consumer guide (`docs/event-consumer-guide.md`) and
> `event_conformance_manifest.toml` must agree with this row.

## 3. Upgrade events

The timelocked upgrade lifecycle emits four events from the `emit_upgrade_*`
helpers in `events_restoration.rs`. The flow itself is specified in
[ADR 0004 — timelocked upgrade](docs/adr/0004-timelocked-upgrade.md) and
[ADR 0005 — upgrade and migrate](docs/adr/0005-upgrade-and-migrate.md).

| Topic | Fields (`#[contracttype]`, declaration order) | Emitting entry point | When emitted |
| --- | --- | --- | --- |
| `up_prop` | `version: u32`, `proposer: Address`, `eta: u64` | `emit_upgrade_proposed` | When an upgrade is proposed and scheduled behind the timelock. |
| `up_fin` | `version: u32`, `by: Address` | `emit_upgrade_finalized` | When a scheduled upgrade is finalized after the timelock has elapsed. |
| `up_canc` | `version: u32`, `by: Address` | `emit_upgrade_cancelled` | When a pending upgrade is cancelled before it is finalized. |
| `up_rb` | `version: u32`, `by: Address` | `emit_upgrade_rollback` | When an upgrade is rolled back to the previous version. |

> **Note on upgrade ordering:** `up_fin` is the terminal event of the upgrade
> flow and is emitted only after all preceding upgrade events (see §6).

## 4. Explicitly excluded topics

`param`, `bonded`, `unbondrq`, `unbondcl`, `slashed`, `tierset`, `rebate`.

> **Name mapping for issue #627.** The issue refers to the rollback emitter as
> `emit_upgrade_rollback`. In this repository the emitter is
> `src/events.rs::emit_upgrade_rolled_back` (free helper) and
> `src/events.rs::EventEmitter::upgrade_rolled_back` (trait method, issue #626),
> both publishing the `EventUpgradeRolledBack` payload under the `rollback`
> topic catalogued above and in `event_conformance_manifest.toml` with
> `emitter_fn = "upgrade_rolled_back"`.

## 3. Restoration-tracked topics

The topics listed as **tracked** in §2 (`uprop`, `expire`, `uqset`, `attest`,
`renounce`, `guardian`, `apause`, `aunpause`) were dropped from the emitter set
during the #176–#197 merge recovery. They stay in the catalogue so subscribers
can reserve them, but they are **not emitted today**. A topic from this list may
only become **Live** when a specific issue restores a real emitter for it — a
`#[contracttype]` payload, a publish call in `src/events.rs`, and a
`#[contractimpl]` entry point that triggers it, plus the matching §2 field list,
manifest entry and snapshot fixture. Absent all of those, the row stays tracked.

## 5. Cross-check against README

The README's "Live emitters today" list names the ten lifecycle topics
`init`, `reg`, `status`, `done`, `fail`, `propose`, `admin`, `relay`, `pause`,
`upgrade`. Every one of those topics appears as a **Live** row in §2 above. If
the README list and this catalogue ever disagree, this file — as validated by
the conformance test against `src/events.rs` and
`event_conformance_manifest.toml` — is authoritative, and the README must be
updated to match.

## 6. Maintenance

- Add or change an event only together with its emitter in `src/events.rs`, the
  `#[contractimpl]` entry point that triggers it, its `[[event]]` block in
  `event_conformance_manifest.toml`, and — when payload bytes change — the
  committed fixture under `fixtures/event_snapshots/`.
- Update this catalogue in the same change. The conformance suite compares the
  §2 rows against the manifest and the payload structs and fails on any drift.
- Do not add speculative or "planned" events. Rows without an emitter must be
  marked **tracked** and reference the issue that tracks their restoration.
- Payload structs are additive-only: append trailing fields, never reorder or
  rename, and bump `schema_version` in `src/types.rs` together with the manifest
  on any breaking change.

## 7. Event Ordering Guarantees

This section records the guaranteed emission order for every entry point that
emits **two or more** events in a single invocation. Entry points that only ever
emit a single event make no ordering claim and are not listed here.

### Multi-Event Entry Points

| Entry point | Events emitted | Guaranteed order |
| --- | --- | --- |
| `complete_transaction` | `status`, `done`, `fee` (when accruing) | `status` **before** `done`; `done` **before** `fee`. |
| `start_processing` | `status` | Single `status` event emitted on the `Pending → Processing` transition. |
| `fail_transaction` | `status`, `fail` | `status` **before** `fail`. |
| `cancel_transaction` | `status`, `cancel` | `status` **before** `cancel`. |
| `retry_transaction` | `status`, `retry` | `status` **before** `retry`. |
| `register_callback` | `reg` | Single `reg` event per registered callback; idempotent replays emit nothing. |
| `batch_register_callback` | one `reg` per item, then one `batch` summary | Per-item `reg` events follow input order; the single `batch` summary is emitted **last** as the completion marker. |
| `merge_duplicate_transactions` | `status`, `merged` | `status` **before** `merged`. |
| `set_forwarding_route` | `fwd` | The forwarding-intent event is emitted strictly **last**; clearing a route emits nothing. |
| upgrade finalize | preceding upgrade events, then `up_fin` | `up_fin` is the terminal event of the flow, emitted only after all preceding upgrade events. |
| upgrade rollback | `rollback` | `rollback` is the terminal event of the rollback path and the only event that path emits on success. |
| `upgrade_and_migrate` | `migrate`, then `upgrade` | The migration event precedes the WASM-swap `upgrade` event; any failure aborts before either is published. |
| post-upgrade self-check | exactly one of `chk_pass` / `chk_fail` | Terminal event of the self-check path. |
| dispute resolution | `dispute`, `dsprslvd` | `dispute` is emitted **before** `dsprslvd` within the same resolution flow. |

### Notes

- **`complete_transaction`** — the `status`-then-`done` ordering is a preserved,
  verified guarantee, asserted by a dedicated ordering test that checks event
  vector positions rather than mere presence; it must not be reordered. When
  fee accrual is enabled (ADR-0008) the trailing `fee` event follows `done`.
- **`fail_transaction` / `cancel_transaction`** — each emits its `status` event
  first and its terminal event second; `fail` and `cancel` are deliberately
  distinct terminal branches (see the lifecycle section below).
- **`batch_register_callback`** — the per-item `reg` events follow the batch's
  input order; the single `batch` summary is always last so consumers can treat
  it as a completion marker.
- **Upgrade lifecycle** — proposal (`up_prop`), cancellation (`up_can`),
  finalization (`up_fin`) and rollback (`rollback`) each emit their own terminal
  event; `up_fin` and `rollback` are terminal events of their respective paths
  and are never followed by another event from the same invocation.
- **`upgrade_and_migrate`** — per ADR-0005 the migration runs before the WASM
  swap and any `Err` aborts the invocation, so storage, the swap and both
  events are rolled back together.
- **Dispute resolution** — `dispute` precedes `dsprslvd` within the same
  resolution flow.

### Single-Event Entry Points

Entry points that emit only a single event require no ordering claim and are
intentionally omitted from the table above. Ordering guarantees are only
recorded for multi-event entry points.
meaningful when two or more events are emitted in one invocation.

## Transaction Lifecycle Terminal Branches

The transaction state machine has two terminal branches:

- **`Failed`** — reachable from any non-terminal state via `fail_transaction`;
  emits `fail` after its `status` event.
- **`Cancelled`** — reachable only from `Pending`/`Processing` via
  `cancel_transaction`; emits `cancel` after its `status` event.
  `Completed`/`Failed` sources are rejected with the state-conflict error, and
  an already-`Cancelled` transaction is rejected the same way; both cases are
  reported through the consolidated `StateConflict` error code with the
  disambiguating detail carried by the emitted events (see
  `docs/error-codes.md`).

### Verification

Each multi-event entry point above has a dedicated ordering-assertion test that
checks the position of events in the emitted events vector, and each payload is
pinned byte-for-byte by a fixture under `fixtures/event_snapshots/`. These
checks are collected and verified together to keep this document in sync with
the contract's behaviour.
checks the position of events in the emitted events vector. These tests are
collected and verified together to keep this document in sync with the
contract's behavior.
