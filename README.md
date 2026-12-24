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

### Admin transfer (two-step)

Admin transfer is a two-step flow (see
**[ADR-0002](./docs/adr/0002-two-step-admin-transfer.md)**):

1. The current admin calls `propose_admin` (in `src/lib.rs`) to nominate the
   next admin address. The nomination is stored as the pending admin.
2. The nominated address calls `accept_admin_transfer` (in `src/admin.rs`) to
   complete the transfer. Before the transfer is applied, the contract runs
   `require_pending_admin` (in `src/admin.rs`) to verify the caller is the
   pending admin.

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
the Redis-based deduplication in the off-chain service. D

/* … truncated 7291 chars — edit only what you need near the top … */

## Handsoff notes

<!-- handsoff-issue-546 -->
- #546: COST_MODEL.md numbers no longer match resource_baseline.toml

<!-- handsoff-issue-629 -->
- #629: CHANGELOG.md has no entry for the guardian revocation feature

<!-- handsoff-issue-580 -->
- #580: initialize accepts a zero admin address without complaint
