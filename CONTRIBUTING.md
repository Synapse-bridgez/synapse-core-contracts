# Contributing to synapse-core-contracts

Thanks for contributing to the Synapse Bridge smart contract. This document
covers the conventions the project uses so your changes land smoothly.

---

## Table of contents

- [Branch and PR conventions](#branch-and-pr-conventions)
- [Local checks](#local-checks)
- [Code style](#code-style)
- [Doc-comment expectations](#doc-comment-expectations)
- [Architecture Decision Records](#architecture-decision-records)
- [Issue tracker](#issue-tracker)

---

## Branch and PR conventions

### Branch naming

| Branch type         | Pattern                           | Example                                  |
|---------------------|-----------------------------------|------------------------------------------|
| Feature / new work  | `feat/<short-description>`        | `feat/pause-endpoint`                    |
| Bug fix             | `fix/<short-description>`         | `fix/idempotency-key-collision`          |
| Documentation       | `docs/<short-description>`        | `docs/adr-relay-signer`                  |
| Refactor            | `refactor/<short-description>`    | `refactor/storage-helpers`               |
| Chore / tooling     | `chore/<short-description>`       | `chore/update-stellar-cli-version`       |

- Branch off `main` for every change — there are no long-lived integration
  branches.
- Delete your branch after the PR is merged.

### Commit messages

Use the [Conventional Commits](https://www.conventionalcommits.org/) format:

```
<type>(<optional scope>): <short summary>

<optional body — wrap at 72 chars>

<optional footer, e.g. Closes #37>
```

Common types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`.

Keep the subject line under **72 characters** and in the imperative mood
("add pause endpoint", not "added" or "adds").

### Pull requests

- **Target branch:** `main`.
- **Title:** mirrors the commit subject (≤ 72 chars, imperative mood).
- **Description:** summarise *what* changed, *why*, and *what was tested*.
  Link the relevant issue with `Closes #<n>` so GitHub closes it on merge.
- Every PR must pass `make check` before review (CI enforces this).
- At least one approval is required before merge.
- Squash-merge is preferred to keep `main` history linear.

---

## Local checks

### One-time setup

```bash
make setup
```

This installs the project's git hooks. The hook lives at
`.git-hooks/pre-commit` and runs `cargo fmt --check` and `cargo clippy`
before every commit — the same gates CI enforces.

To point git at the hook, run:

```bash
make hooks
```

which is a shortcut for:

```bash
git config core.hooksPath .git-hooks
```

Run it once per clone. You can confirm it took effect with
`git config core.hooksPath`, which should print `.git-hooks`.

If you prefer to install the hook manually, run:

```bash
git config core.hooksPath .git-hooks
```

This is the same command `make setup` uses; the hook lives at
`.git-hooks/pre-commit`. When a check fails, the hook prints the command that
fixes it (`cargo fmt --all` for formatting, `cargo clippy --fix` for lints).

`make check` runs a preflight that warns (without failing) when the hook is
not installed, so you know your local gates differ from CI.

### Full check suite

```bash
make check
```

`make check` runs **fmt → clippy → test → wasm build** in order.  A green
`make check` locally means the same commit will pass CI.

Each stage prints a `==> stage: <name>` banner before it runs. If a stage
fails, `make check` prints `make check: stage '<name>' failed` and exits non-zero, so
the failing stage is named directly in the output.

| Target       | What it runs                                                    |
|--------------|-----------------------------------------------------------------|
| `make fmt`   | `cargo fmt --all -- --check`                                    |
| `make clippy`| `cargo clippy --all-targets --all-features -- -D warnings`      |
| `make test`  | `cargo test --verbose`                                          |
| `make wasm`  | `cargo build --target wasm32-unknown-unknown --release`         |
| `make build` | `cargo build --verbose` (quick debug build)                     |
| `make check` | all of the above, in order                                      |

### Schema migration check

```bash
make check-schema-migration
```

Verifies that the `schema_version()` reported by the release WASM has an exact
matching entry in `migrations.toml`. Run this after any schema-version bump
and before merging an upgrade-related PR. This target is **not** wired into
`make check` — it requires a pre-built release WASM (`make wasm`) and is meant
to be run explicitly as part of the upgrade workflow documented in
`DEPLOYMENT.md`.

### Auto-fix formatting

```bash
cargo fmt --all
```

Run this before committing if `make fmt` fails.

---

## Code style

- Follow `rustfmt.toml` settings; `make fmt` is the arbiter.
- No `clippy` warnings — `-D warnings` is enforced. See [Lints](#lints).
- Prefer `?` for error propagation over explicit `match` on `Result`.
- Keep `lib.rs` entry-points thin — delegate to the relevant module
  (`storage.rs`, `validation.rs`, `admin.rs`, `events.rs`).
- Write tests in `tests.rs` (or a dedicated `test_*.rs` file for a focused
  concern). One test per entry-point as a minimum; edge cases go in the same
  module.

### Changing an event

When adding or changing an event in `src/events.rs`, you must also update
`event_conformance_manifest.toml`. The conformance test in
`src/test_events_conformance.rs` validates every event definition against
that manifest and will fail CI if the manifest is not kept in sync.

### Lints

`Cargo.toml`'s `[lints.clippy]` table enables `clippy::pedantic`,
`clippy::nursery` and `clippy::cargo` in addition to the default set, and
`make clippy` / CI deny every warning. Rules for exceptions:

- Never allow a whole group. Opt out one lint at a time.
- Every `allow` carries a one-line justification on the same line or the line
  above it.
- Prefer the narrowest scope: a single item (`#[allow(clippy::x)] // why`)
  over a module, and a module over the crate-wide table in `Cargo.toml`.
- Fix the code rather than allowing the lint whenever the fix is reasonable.

Current crate-wide exceptions (in `Cargo.toml`): `multiple_crate_versions`
(transitive soroban-sdk dependencies) and `must_use_candidate` (no effect on
`#[contractimpl]` ABI methods). Scoped exceptions:
`needless_pass_by_value` on the `#[contractimpl]` block (the contract ABI
requires by-value arguments), and a handful of individually commented
`#[allow]`s next to the code they cover.

---

## Doc-comment expectations

### Every `ContractError` variant must have a doc comment

Explain *when* the error fires and *who* receives it (caller or contract
internals). This makes the error index self-documenting and surfaces context
that would otherwise live only in PR threads.

```rust
/// Returned by `register_callback` when a transaction record already exists
/// for the given `transaction_id`, regardless of idempotency-key state (this
/// guards against replay after the idempotency key's own TTL has expired).
DuplicateRequest = 40,
```

### Every event struct must have a doc comment

Explain *which entry-point* emits the event and the *minimum condition*
required for emission.

```rust
/// Emitted by [`SynapseCoreContract::register_callback`] when a new
/// [`Transaction`] is persisted for the first time.
#[contracttype]
pub struct EventTransactionRegistered {
    pub tx_id: String,
    pub stellar_account: String,
    pub amount: i128,
    pub asset_code: String,
    pub anchor_transaction_id: String,
    pub ledger: u32,
}
```

### Public entry-points

Every `#[contractimpl]` method should have a doc comment covering:

1. **What it does** (one sentence).
2. **Access control** — who may call it.
3. **Errors** — list each `ContractError` variant it can return.
4. **Events** — list each event it may emit.

---

## Architecture Decision Records

Non-obvious decisions (trust model choices, storage tier trade-offs, auth
model splits, pause semantics, …) are recorded as Architecture Decision
Records in [`docs/adr/`](./docs/adr/).

Before opening a PR that makes a consequential design choice, check whether
an ADR already exists for it. If not, add one — the [`docs/adr/README.md`](./docs/adr/README.md)
has a template and guidance on what "consequential" means.

ADRs live forever and are never deleted. If a decision is reversed, add a new
ADR that supersedes the old one and link them.

---

## Issue tracker

- Bug reports and feature requests go i

/* … truncated 235 chars — edit only what you need near the top … */
