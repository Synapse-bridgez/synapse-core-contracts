# synapse-core-contract

> **Soroban smart contract** — Phase 1 of the [Synapse Bridge](https://github.com/synapse-bridgez) ecosystem.

This contract is the **on-chain mirror** of the `synapse-core` off-chain relay service.  
It provides an auditable, idempotent transaction registry on Stellar and drives the  
three-phase lifecycle that ultimately bridges fiat deposits to cross-chain assets.

---

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                     Synapse Bridge Ecosystem                    │
│                                                                 │
│   Phase 1: Fiat Gateway          Phase 2         Phase 3        │
│   ┌──────────────┐          ┌───────────┐   ┌──────────────┐   │
│   │ synapse-core │  ──────► │   Swap    │──►│ Cross-Chain  │   │
│   │  (off-chain) │          │  Engine   │   │   Bridge     │   │
│   └──────┬───────┘          └───────────┘   └──────────────┘   │
│          │ relay_signer                                         │
│          ▼                                                      │
│   ┌──────────────────────────────┐                             │
│   │  synapse-core-contract       │  ◄── this repo             │
│   │  (on-chain registry)         │                             │
│   └──────────────────────────────┘                             │
└─────────────────────────────────────────────────────────────────┘
```

### Transaction lifecycle (on-chain)

```
Pending ──► Processing ──► Completed
        └──────────────► Failed
        └──────────────► Cancelled   (cancel_transaction; from Pending/Processing)
```

| Transition              | Caller            | Entry-point              |
|-------------------------|-------------------|--------------------------|
| `→ Pending`             | `relay_signer`    | `register_callback()`    |
| `Pending → Processing`  | relay or admin    | `start_processing()`     |
| `Processing → Completed`| relay or admin    | `complete_transaction()` |
| `* → Failed`            | relay or admin    | `fail_transaction()`     |
| `Pending/Processing → Cancelled` | relay or admin | `cancel_transaction()` |

---

## Read-only queries

These entry points do not mutate state and do not require admin auth, so a
client can call them to discover contract state before submitting a write:

- `get_pause_state() -> PauseState` — returns the current pause flag and, if
  available, the reason recorded when the pause was engaged (issue #470). This
  lets callers — including those relying on assistive tech to read the result —
  learn the pause state up front, rather than discovering it only via a
  rejected `register_callback` / `withdraw_treasury` call (`ContractPaused`).

## Module layout

```
src/
├── lib.rs          ← contract entry-point, all public #[contractimpl] methods
├── types.rs        ← Transaction, TransactionStatus, CallbackPayload, StorageKey, ContractError
├── storage.rs      ← ledger read/write helpers (persistent / temporary / instance)
├── events.rs       ← typed event structs + EventEmitter
├── validation.rs   ← stateless input guards
├── admin.rs        ← role-based access control (admin + relay_signer)
├── tests.rs        ← integration tests (one or more per entry-point)
├── test_pause.rs   ← pause/circuit-breaker + upgrade tests
└── test_events_conformance.rs  ← CI-enforced event-schema conformance gate (issue #113)

event_conformance_manifest.toml  ← canonical event-schema ground truth (checked by test_events_conformance)

EVENTS.md           ← locked event schema (topics, payloads, ordering, semver)
CHANGELOG.md        ← release notes; Event schema section for subscribers
DECISIONS.md        ← architectural decision records
```

---

## What is implemented

| Component        | Status      | Notes                                                      |
|------------------|-------------|-------------------------------------------------------------|
| `types.rs`        | ✅ Complete | All structs, enums, error codes defined                     |
| `lib.rs`          | ✅ Complete | All `#[contractimpl]` entry points implemented               |
| `storage.rs`      | ✅ Complete | Persistent/temporary/instance read-write helpers, TTL extension |
| `events.rs`       | ✅ Complete | All 10 events wired; see [`EVENTS.md`](./EVENTS.md)          |
| `validation.rs`   | ✅ Complete | Full SEP-23 strkey CRC16 check + length caps on all string fields |
| `admin.rs`        | ✅ Complete | Role-based access control (admin / relay signer)             |
| `tests.rs` / `test_pause.rs` | ✅ Complete | 68 tests covering happy paths, auth failures, invalid input, idempotency, state-machine guards, pause/upgrade |
| `test_events_conformance.rs` | ✅ Complete | 10 CI-gate tests: 2 primary conformance checks (events.rs + EVENTS.md vs manifest), manifest well-formedness, all-topics check, and 5 drift-detection fixtures (issue #113) |

See [`THREAT_MODEL.md`](./THREAT_MODEL.md) for the pre-audit self-review and
remaining open (accepted-risk or design-level) findings.

---

## Getting started

### Prerequisites

- Rust 1.81+ with `wasm32-unknown-unknown` target  
- `stellar-cli` ≥ 22.x
- `make` (pre-installed on macOS/Linux; on Windows use [WSL](https://learn.microsoft.com/en-us/windows/wsl/) or [GNU Make for Windows](https://gnuwin32.sourceforge.net/packages/make.htm))

```bash
rustup target add wasm32-unknown-unknown
cargo install --locked stellar-cli --features opt
```

### First-time setup

After cloning, run the one-time setup to install the pre-commit hook:

```bash
make setup
```

This registers `.git-hooks/pre-commit` so that every commit automatically
runs `cargo fmt --check` and `cargo clippy` before it is accepted locally —
the same checks CI enforces.

### Run the full check suite

```bash
make check
```

`make check` runs **fmt → clippy → test → wasm build** in order, using
exactly the same flags as the CI job. A green `make check` on your machine
means the same commit will pass CI.

| Target | Command it runs |
|---|---|
| `make fmt` | `cargo fmt --all -- --check` |
| `make clippy` | `cargo clippy --all-targets -- -D warnings` |
| `make test` | `cargo test --verbose` |
| `make wasm` | `cargo build --target wasm32-unknown-unknown --release` |
| `make build` | `cargo build --verbose` (quick debug build) |
| `make check` | all of the above, in order |

### Build

```bash
# Debug build
make build

# Release wasm artefact
make wasm
```

### Test

```bash
make test
# or directly:
cargo test
```

### Deploy

See **[DEPLOYMENT.md](./DEPLOYMENT.md)** for a full deployment guide covering
initialisation, upgrade, post-deployment checklist, admin key requirements, and
monitoring setup.

### Cost estimates

See **[COST_MODEL.md](./COST_MODEL.md)** for the per-transaction XLM cost
model, including persistent and temporary storage footprints, rent fees, and
monthly budget projections at various volumes.

---

## Contributing

See **[CONTRIBUTING.md](./CONTRIBUTING.md)** for branch/PR conventions, how to
run the local check suite, doc-comment expectations, and guidance on when to
write an Architecture Decision Record.

---

## Key design decisions

Non-obvious decisions are recorded as Architecture Decision Records in
[`docs/adr/`](./docs/adr/). The ADR log is the canonical place to understand
*why* a design choice was made, what alternatives were considered, and what
trade-offs were accepted.

### Why relay_signer instead of direct Anchor Platform calls?

The Anchor Platform can't sign Stellar transactions directly; the off-chain  
`synapse-core` service acts as the authenticated relay. The contract trusts one  
specific `relay_signer` address whose key is held by the relay service.  
See **[ADR-0001](./docs/adr/0001-relay-signer-trust-model.md)** for the full
trust-model analysis.

### Idempotency (on-chain)

Idempotency keys are stored in **temporary** ledger storage (~24 h TTL), mirroring  
the Redis-based deduplication in the off-chain service. Duplicate `register_callback`  
calls within the window return the original `tx_id` without re-writing.

A second, durable guard also rejects any `register_callback` whose
`transaction_id` already has a stored record — regardless of idempotency-key
state — so a replay arriving after the 24h window still cannot overwrite an
existing (possibly `Completed`/`Failed`) transaction.

### Storage tiers

| Data             | Tier        | Reason                                  |
|------------------|-------------|-----------------------------------------|
| Admin / relay    | `persistent`| Must survive contract instance restore  |
| Transactions     | `persistent`| Long-lived audit record, stored packed as `StoredTransaction` |
| Status index     | `persistent`| One slot entry per transaction + a count per status |
| Idempotency keys | `temporary` | Self-expiring after 24 h (≈18 000 ledgers) |
| Relay approvals  | `temporary` | Co-signer approvals, consumed by the next relay call |
| Init / pause flags, relay signer set, default ceiling | `instance` | Small, read on hot paths; loaded with every invocation anyway |

### In-Place Contract Upgradability

**Status:** ✅ Supported

This contract includes an `upgrade(new_wasm_hash, expected_schema_version)`
entry point gated by the admin role — the `expected_schema_version` argument
must match the on-chain schema version (`schema_version()`) or the call is
rejected before touching WASM.  The full rationale, trade-off analysis, and
upgrade-boundary guarantees are documented in [`DECISIONS.md`](./DECISIONS.md).

**Key guarantee:** Persistent and instance storage survive a same-schema upgrade.
Only temporary storage (idempotency keys) is evicted — acceptable because their
TTL is short and the contract rejects duplicates via existing transaction records.

**Trust requirement:** The admin key **MUST** be held by a multisig (≥3-of-5) or
a DAO.  Admin-key compromise allows arbitrary WASM deployment, not just role
rotation.  See [`DECISIONS.md`](./DECISIONS.md#6-trust-assumptions) for the full
trust model.

**When to upgrade:**
- Bug fixes in contract logic
- Adding new read-only queries or event fields
- State-machine extensions for future phases

**When to deploy fresh:**
- Breaking changes to `Transaction` struct layout or `StorageKey` variants
- Fundamental access-control model changes
- WASM size exceeds Soroban deployment constraints (`contract_max_size_bytes`,
  currently 131 072 bytes on mainnet/testnet). CI fails well before that: see
  `wasm_size.toml` and [`COST_MODEL.md` §13](./COST_MODEL.md#13-release-wasm-size-gate-122).

### Event schema as a stable public API

**Status:** 🔒 Locked (documented)

Once Phase 2 (Swap Engine) and Phase 3 (Cross-Chain Bridge) subscribe to this
contract’s events, topic names, payload field types/order, and multi-event
emission order are a **cross-repo API**. They do not share this repository’s
PR review or release cadence.

- **Catalogue + ordering:** [`EVENTS.md`](./EVENTS.md) — topics, `#[contracttype]`
  fields, emitting entry-points, and the guaranteed multi-event emission order for
  every entry point that emits 2+ events (see
  [`EVENTS.md` → Multi-event emission order](./EVENTS.md#6-multi-event-emission-order)).
  Each ordering is enforced by a dedicated integration test asserting the events
  vector's order, not just presence.
- **Semver:** Additive trailing fields / new events → minor or patch bump of
  `version()`. Removal, rename, reorder, type change, or emission-order change →
  **major** bump with advance notice to subscriber teams
  ([policy](./EVENTS.md#5-semver-policy)).
- **Subscriber-facing diffs:** [`CHANGELOG.md` → Event schema](./CHANGELOG.md#event-schema)
  only — separate from general code notes.

The authoritative list of topics the contract can emit is the set of
`pub const … Symbol` declarations in `src/events.rs`. Every topic named here
exists as a constant there; do not subscribe to a topic that has no matching
constant.

| Constant (src/events.rs) | Topic string | Emitting entry-point(s) |
|--------------------------|--------------|-------------------------|
| `TOPIC_INIT` | `"init"` | `initialize` |
| `UPGRADE_TOPIC` | `"upgrade"` | `upgrade` |
| `GUARDIAN_REVOKE_TOPIC` | `"guardian_revoke"` | guardian revocation entry-point |
| `RELAY_TOPIC` | `"relay"` | `set_relay_signer` |
| `REG_TOPIC` | `"reg"` | `register_callback` |
| `FAIL_TOPIC` | `"fail"` | `fail_transaction` |
| `CANCEL_TOPIC` | `"cancel"` | `cancel_transaction` |
| `FORWARDING_INTENT` | `"fwd_intent"` | `set_forwarding_route` |
| `COLLATERAL_BONDED` | `"bonded"` | `bond_collateral` |
| `COLLATERAL_UNBONDED` | `"unbonded"` | `unbond_collateral` |
| `UNBOND_CLAIMED` | `"claimed"` | `claim_unbond` |
| *(string literal)* | `"status"` | `start_processing`, `complete_transaction` |
| *(string literal)* | `"done"` | `complete_transaction` |

The full catalogue with payload shapes and ordering guarantees is in
[`EVENTS.md`](./EVENTS.md).

## Handsoff notes

<!-- handsoff-issue-92 -->
- #92: [High] Add upgrade-simulation testnet tooling replaying mainnet storage snapshots
<!-- handsoff-issue-102 -->
- #102: [High] Add a cold-storage export entry point for pre-eviction off-chain archival
<!-- handsoff-issue-170 -->
- #170: [High] Add a `get_contract_invariants_report()` self-verifying audit query

<!-- handsoff-issue-160 -->
- #160: [High] Add rate-limited guards on unbounded-pagination read-only queries

<!-- handsoff-issue-162 -->
- #162: [High] Implement `verify_transaction_proof()` producing a Merkle-style inclusion proof

<!-- handsoff-issue-164 -->
- #164: [High] Add `get_fee_schedule()`/`get_parameter_registry()` read-only queries

<!-- handsoff-issue-165 -->
- #165: [High] Add cross-contract read-only interface stubs for a future Swap Engine

<!-- handsoff-issue-166 -->
- #166: [High] Add a `get_dispute_queue()` query listing transactions pending review

<!-- handsoff-issue-156 -->
- #156: [High] Add a phase-router forwarding-intent query for future Swap Engine polling

<!-- handsoff-issue-281 -->
- #281: Restore `slash_signer` for provable relay-signer misbehavior

<!-- handsoff-issue-282 -->
- #282: Restore `set_anchor_tier` / `get_anchor_tier` / `compute_effective_fee`

<!-- handsoff-issue-283 -->
- #283: Restore `set_param` / `get_param` on-chain parameter registry

<!-- handsoff-issue-277 -->
- #277: Restore `dispute_transaction` / `resolve_dispute` / `is_disputed`

<!-- handsoff-issue-273 -->
- #273: Restore `retry_transaction(tx_id, caller)` with a bounded retry counter

<!-- handsoff-issue-274 -->
- #274: Restore `batch_register_callback` with the `MAX_BATCH_SIZE = 7` budget

<!-- handsoff-issue-285 -->
- #285: Restore fee accrual on `complete_transaction`

<!-- handsoff-issue-309 -->
- #309: Restore `post_upgrade_self_check` entry point and `SelfCheckFailed`

<!-- handsoff-issue-311 -->
- #311: Restore bounded `get_upgrade_history` end-to-end (integration pass)

<!-- handsoff-issue-316 -->
- #316: Restore `schema_compatibility_range` / `set_schema_compatibility_range`

<!-- handsoff-issue-199 -->
- #199: Restore entry points lost in the #176–#197 squash merges (un-quarantine 21 tests)

<!-- handsoff-issue-442 -->
- #442: Treasury withdrawal reports success when the balance read fails
