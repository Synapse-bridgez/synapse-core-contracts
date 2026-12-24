# Event Consumer Guide

This guide is the companion to [`EVENTS.md`](../EVENTS.md). `EVENTS.md` is the
locked, prose-and-table schema for every event the contract emits; this document
shows how to *consume* those events correctly, including a reference decoder and
topic-filtering guidance for common use cases.

> **Why this exists.** Every subscriber (synapse-web's event poller today, and
> eventually Phase 2/3 contracts and their own off-chain services) previously had
> to independently translate `EVENTS.md`'s prose into working decode logic. That
> is a reliable source of "subscriber misread the docs" bugs. The reference
> decoder below is the single, tested translation of the schema into code.

## Accessibility

This guide is written to be navigable with a keyboard and a screen reader. Each
section uses a single `##` heading with a numbered title, and subsections use
`###`; screen-reader users can jump between headings (for example with the
heading-navigation shortcut in their reader) to reach the topic layout, the
reference decoder, or the ordering guarantees directly. Code blocks are fenced
with a language tag (`text`, `rust`, `ts`, `sh`) so readers announce them as
code and syntax-aware tools can highlight them; the surrounding prose always
names the block's purpose before it appears.

To inspect the event stream itself in a terminal, use the readable renderer
`render_last_events_readable` in [`src/test_support.rs`](../src/test_support.rs)
rather than raw XDR dumps. It prints one event per line with the topic name and
payload fields spelled out, which a screen reader can read linearly without
having to decode nested maps. Pipe its output through your terminal's pager or
redirect it to a file and read it with your screen reader's browse mode; the
line-per-event layout keeps cursor movement predictable.

- **Keyboard navigation:** use heading jumps to move between `##` sections and
  `###` subsections; code blocks are reachable as single focusable units.
- **Screen-reader output:** prefer `render_last_events_readable` over raw
  `Env::events().all()` dumps so topic names and field names are announced as
  text.
- **Related reading:** finality and confirmation semantics are documented in
  [`docs/event-finality.md`](./event-finality.md); this section does not repeat
  them.

## Registration and duplicate detection (issue #484)

`register_callback` emits a `reg` event **only on the first successful
registration** for a given `transaction_id`. A second call with the same
`transaction_id` (regardless of `idempotency_key`) returns
`ContractError::DuplicateRequest` and emits no event. Consumers relying on
`reg` events do not need to deduplicate: each `transaction_id` produces at most
one `reg` event per contract lifetime.

## 1. Topic layout

Every event is published with **two** topics and a typed struct payload
(see [`EVENTS.md` §1](../EVENTS.md#1-wire-format)):

```text
topics: [ Symbol("synapse"), Symbol("<event_name>") ]
data:   #[contracttype] struct, encoded as an XDR map keyed by field name
```

Filter on `topics[0] == "synapse"` and dispatch on `topics[1]`. The full list of
`topics[1]` values, with the struct each one carries, is the
[`EVENTS.md` §2 table](../EVENTS.md#2-implementation-status). That table is
machine-checked against `src/events.rs` in CI
(`event_decoder_covers_catalogued_topics`), so it is the list a decoder must
cover.

> If `src/events.rs` gains a new event, add a decoder arm in section 2. A
> missing arm is a completeness bug, not a nice-to-have.

### `batch_processed` (emitted by `emit_batch_processed` in `final_events.rs`)

`emit_batch_processed` publishes the batch summary with the following topics
and payload tuple fields, in this exact order (see
[`final_events.rs`](../final_events.rs)):

```text
topics: [ Symbol("batch"), Symbol("process") ]
data:   (batch_id: u32, total_count: u32, tx_ids: Vec<Symbol>)
```

> **Note:** the topics for `batch_processed` are `("batch", "process")`, not
> `("synapse", "batch_processed")`. Filter on `topics[0] == "batch"` and
> `topics[1] == "process"` to match this event. `batch_id` is a `u32` (not
> `u64`); `total_count` is the number of items in the batch; `tx_ids` is a
> `Vec<Symbol>` of the processed transaction identifiers.

Decode by reading the tuple fields positionally in the order above. This is
the authoritative shape drawn directly from `final_events.rs`; any older
description that lists different fields (`processed_count`, `failed_count`,
`total_amount`) or a different field order is stale.

### Registering callbacks (`register_callback` and `batch_register_callback`)

The two entry points for callback ingestion have the following signatures as
implemented in [`src/lib.rs`](../src/lib.rs):

```rust
// Single registration — relay signer only.
// Returns the transaction ID on success (or the existing ID if the
// idempotency key was already seen within its TTL).
pub fn register_callback(env: Env, payload: CallbackPayload) -> Result<String, ContractError>

// Batch registration — relay signer only (passed as `caller`).
// All items are validated before any write; a failure rejects the whole batch.
// Returns the number of items written on success.
pub fn batch_register_callback(
    env: Env,
    payloads: Vec<CallbackPayload>,
    caller: Address,
) -> Result<u32, ContractError>
```

`CallbackPayload` fields (from `src/types.rs`):

```rust
pub struct CallbackPayload {
    pub transaction_id: String,
    pub stellar_account: String,
    pub amount: i128,
    pub asset_code: String,
    pub asset_issuer: String,
    pub idempotency_key: String,
    pub anchor_transaction_id: String,
    pub callback_type: CallbackType,  // Deposit = 0, Withdrawal = 1
    pub callback_status: String,
}
```

> **`MAX_TAGS_PER_TRANSACTION`** — after a transaction is registered, up to
> `MAX_TAGS_PER_TRANSACTION` (currently **10**) tags may be attached via
> `add_transaction_tag`. Supplying a tag when this limit is already reached
> causes the call to return `ContractError::TagLimitExceeded` and emits a
> `taglimit` event carrying the supplied count and the limit. See
> `src/types.rs` for the constant definition.

## 2. Reference decoder (Rust)

The module below is a standalone reference, written against the structs in
`src/events.rs`. The crate is a `cdylib` and its `events` module is private, so
copy the `#[contracttype]` structs you need into your indexer (field names,
types and order must match exactly) and add one arm per topic in the §2 table.
Only a few arms are shown here.

```rust
use soroban_sdk::{Env, Symbol, TryFromVal, Val, Vec};

// Copied verbatim from src/events.rs.
use crate::synapse_events::{
    EventStatusChanged, EventTransactionCompleted, EventTransactionRegistered,
};

#[derive(Debug)]
pub enum ContractEvent {
    Registered(EventTransactionRegistered),
    StatusChanged(EventStatusChanged),
    Completed(EventTransactionCompleted),
    // … one variant per topic in EVENTS.md §2
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Not a Synapse event (`topics[0] != "synapse"` or fewer than 2 topics).
    NotSynapse,
    /// `topics[1]` is not in EVENTS.md §2.
    UnknownTopic(Symbol),
    /// The payload did not match the topic's struct.
    MalformedPayload(Symbol),
}

/// Decode one event from `(topics, data)` as returned by
/// `Env::events().all()` or the RPC `getEvents` response.
///
/// Returns an error instead of panicking so one malformed event cannot take
/// down a long-running poller.
pub fn decode(env: &Env, topics: &Vec<Val>, data: Val) -> Result<ContractEvent, DecodeError> {
    let symbol = |i| {
        topics
            .get(i)
            .and_then(|t| Symbol::try_from_val(env, &t).ok())
            .ok_or(DecodeError::NotSynapse)
    };
    if symbol(0)? != Symbol::new(env, "synapse") {
        return Err(DecodeError::NotSynapse);
    }
    let name = symbol(1)?;
    let malformed = |_| DecodeError::MalformedPayload(name.clone());

    if name == Symbol::new(env, "reg") {
        EventTransactionRegistered::try_from_val(env, &data)
            .map(ContractEvent::Registered)
            .map_err(malformed)
    } else if name == Symbol::new(env, "status") {
        EventStatusChanged::try_from_val(env, &data)
            .map(ContractEvent::StatusChanged)
            .map_err(malformed)
    } else if name == Symbol::new(env, "done") {
        EventTransactionCompleted::try_from_val(env, &data)
            .map(ContractEvent::Completed)
            .map_err(malformed)
    } else {
        Err(DecodeError::UnknownTopic(name))
    }
}
```

Two topic pairs share a struct: `rs_prop` / `rs_canc` both carry
`EventRelaySignerChange`, and `rs_add` / `rs_rm` both carry
`EventRelaySignerMembership`. Dispatch on the topic, not the payload shape.

### Validating against a real testnet deployment

Synthetic fixtures are not sufficient — decode drift is exactly the bug class
this module exists to prevent. Before merging a change to `src/events.rs`:

1. Deploy the contract to testnet and exercise the events you decode.
2. Fetch the raw events via the RPC `getEvents` endpoint (or
   `Env::events().all()` in a test).
3. Feed each raw `(topics, data)` pair through [`decode`] and assert the result
   equals the expected [`ContractEvent`].
4. Record the testnet transaction hashes in the PR description so a reviewer can
   reproduce the decode against the same real events.

### Keeping the decoder in sync (CI)

CI runs `event_decoder_covers_catalogued_topics`, which fails if the
EVENTS.md §2 table and `src/events.rs` disagree on any topic or emitter. That
keeps the *index* of topics honest; your decoder still needs an arm per topic.
For this guide, a cheap extra guard is:

```sh
# Fail if events.rs changed but the consumer guide did not.
if git diff --name-only "$BASE"...HEAD | grep -q '^src/events.rs$' \
   && ! git diff --name-only "$BASE"...HEAD | grep -q '^docs/event-consumer-guide.md$'; then
  echo "src/events.rs changed; update docs/event-consumer-guide.md" >&2
  exit 1
fi
```

At minimum, document this as a manual verification step in the PR checklist.

## 3. Porting to TypeScript (for `synapse-web`)

`synapse-web`'s event poller is the existing consumer, so the Rust module above
is the source of truth and the TypeScript port must mirror it arm-for-arm.

- **Topics.** `topics[0]` is always `"synapse"` and `topics[1]` is the event
  name. In `@stellar/stellar-sdk` each arrives as an `xdr.ScVal`; convert with
  `scValToNative` and compare against the names in the EVENTS.md §2 table.
- **Payloads.** The payload is a `#[contracttype]` struct, encoded as an XDR
  map. `scValToNative(event.value)` yields a plain object keyed by the field
  names in EVENTS.md §3. Read fields by name.
- **Addresses.** `scValToNative` returns the `G...`/`C...` string form; keep it
  as a string rather than re-wrapping it.
- **Unknown topics.** Mirror the Rust `UnknownTopic` arm: log and skip, never
  throw, so a newly added event cannot crash the poller.

```ts
// Mirror of the Rust `decode` above. Keep arms in the same order.
function decode(event: { topic: xdr.ScVal[]; value: xdr.ScVal }) {
  if (event.topic.length < 2 || scValToNative(event.topic[0]) !== "synapse") {
    return { type: "not_synapse" };
  }
  const name = scValToNative(event.topic[1]);
  const data = scValToNative(event.value);
  switch (name) {
    case "reg":    return { type: "registered", txId: data.tx_id, amount: data.amount };
    case "status": return { type: "status", txId: data.tx_id, from: data.old_status, to: data.new_status };
    case "done":   return { type: "completed", txId: data.tx_id, hash: data.stellar_tx_hash };
    default:       return { type: "unknown", name, data };
  }
}
```

## 4. Ordering guarantees

### Within a single invocation

The contract provides **documented, tested ordering guarantees** for every
entry point that emits more than one event per invocation. These guarantees are
enforced at the source in `src/events.rs` — the helpers publish events in a
fixed sequence — and each is asserted by a dedicated ordering test that checks
the events vector's order, not merely presence.

| Entry point | Events emitted | Guaranteed order |
| --- | --- | --- |
