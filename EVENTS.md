# Events

This document is the **locked event schema** for the contract. It is the single
source of truth for the events the contract emits, and it is checked against the
implementation by the automated conformance test (issues #43/#44). Any change to
an emitted event — its topic, its field list, or its emitting entry point — must
be reflected here in the same PR, or the conformance check will fail.

The schema is "locked" in the sense that it is authoritative and machine-checked:
it is not a wish list of events we would like to have. Only events that have a
real, working emitter in `src/events.rs` and a corresponding `#[contractimpl]`
entry point are catalogued below.

## 1. Conventions

- **Topic** — the symbol under which the event is published. Topics are short,
  stable identifiers; they are part of the public ABI and must not be renamed
  without a coordinated off-chain migration.
- **Fields** — the `#[contracttype]` payload struct for the event, listed in
  declaration order with the field name and its Soroban type. Field order is
  significant: it is the serialization order of the payload.
- **Emitter** — the `#[contractimpl]` entry point that publishes the event.
- **Ordering** — where a single entry point publishes more than one event, the
  guaranteed emission order is stated explicitly (issue #45). Off-chain
  consumers may rely on this ordering.

## 2. Event catalogue

Each row below corresponds to exactly one event with a working emitter. The
original ten "live emitters" from the README (`init`, `reg`, `status`, `done`,
`fail`, `propose`, `admin`, `relay`, `pause`, `upgrade`) are all present, plus
any events restored by issues #32–#40.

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

> **Note on ordering (issue #45):** the only entry point that publishes more
> than one event is `complete_transaction`, which emits `status` followed by
> `done`. All other entry points publish exactly one event, so no ordering
> guarantee applies beyond the single emission.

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

The following eight topics were **removed** in commit `5f66065` because they
were never emitted by any code path:

- `expire`
- `uqset`
- `uprop`
- `attest`
- `renounce`
- `guardian`
- `apause`
- `aunpause`

These topics are **excluded from the locked schema**. They must not be
reintroduced merely because they once appeared in an earlier version of this
document. A topic from this list may only be added back if a specific issue in
this wave demonstrably restores a real emitter for it — that is, a
`#[contracttype]` payload, a publish call in `src/events.rs`, and a
`#[contractimpl]` entry point that triggers it. Absent all three, the topic
stays out.

## 5. Cross-check against README

The README's "Live emitters today" list is:

`init`, `reg`, `status`, `done`, `fail`, `propose`, `admin`, `relay`, `pause`,
`upgrade`

Every one of these ten topics appears in the §2 catalogue above. Any event
added by issues #32–#40 is catalogued alongside them. If the README list and
this catalogue ever disagree, this file — as validated by the conformance test
against `src/events.rs` — is authoritative, and the README must be updated to
match.

## 6. Maintenance

- Add or change an event only together with its emitter in `src/events.rs` and
  its entry point in the `#[contractimpl]` block.
- Update this catalogue in the same PR. The conformance test (issues #43/#44)
  compares the §2 rows against the actual emitters and fails on any drift.
- Do not add speculative or "planned" events. This document describes what the
  contract emits today, not what it might emit later.

## 7. Event Ordering Guarantees

This section records the guaranteed emission order for every entry point that
emits **two or more** events in a single invocation. Entry points that only ever
emit a single event make no ordering claim and are not listed here.

### Multi-Event Entry Points

| Entry point | Events emitted | Guaranteed order |
| --- | --- | --- |
| `complete_transaction` | `status`, `done` | `status` is emitted **before** `done`. |
| `start_processing` | `status` | Single `status` event emitted on the `Pending → Processing` transition. |
| `cancel_transaction` | `status`, `cancel` | `status` is emitted **before** `cancel`. |
| `register_callback` | `reg` | Single `reg` event emitted per registered callback. |
| `batch_register_callback` | one `reg` per item, then one `batch` summary | All per-item `reg` events are emitted **in input order**, followed by exactly one `batch` summary event **last**. |
| upgrade finalize | preceding upgrade events, then `up_fin` | `up_fin` is emitted **after** all preceding upgrade events. |
| dispute resolution | `dispute_raised`, `dispute_resolved` | `dispute_raised` is emitted **before** `dispute_resolved`. |

### Notes

- **`complete_transaction`** — the `status`-then-`done` ordering is a preserved, verified guarantee. It is asserted by a dedicated ordering test (asserting the events vector's order, not merely presence) and must not be reordered.
- **`start_processing`** — emits a single `status` event on the `Pending → Processing` transition; no ordering claim applies.
- **`cancel_transaction`** — the `status`-then-`cancel` ordering is a preserved guarantee. `cancel` is the terminal event of the `Cancelled` branch (a documented second terminal branch alongside `Failed`), reachable only from `Pending`/`Processing`.
- **`register_callback`** — emits a single `reg` event per registered callback; no ordering claim applies.
- **`batch_register_callback`** — per-item `reg` events follow the input order of the batch; the single `batch` summary is always emitted last so consumers can treat it as a completion marker.
- **Upgrade finalize** — `up_fin` is the terminal event of the flow and is emitted only after all preceding upgrade events.
- **Dispute resolution** — `dispute_raised` precedes `dispute_resolved` within the same resolution flow.

### Single-Event Entry Points

Entry points that emit only a single event require no ordering claim and are
intentionally omitted from the table above. Ordering guarantees are only
recorded for multi-event entry points.
