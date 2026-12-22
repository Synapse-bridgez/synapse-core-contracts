# ADR-0005 — Bounded `upgrade_and_migrate` + migration registry

> **Status:** Accepted
> **Date:** 2026-Q3
> **Deciders:** Synapse Bridge core team, contract author
> **Issues:** #82 (mechanism); coordinates with #83 rollback guard

---

## Context

Same-schema in-place upgrades leave storage untouched. Schema-changing
work (compact encoding, key namespacing) needs an on-chain migration
primitive with clear failure semantics and resource bounds.

---

## Options considered

### Option A — Atomic migrate-then-swap with versioned registry ✅

`upgrade_and_migrate(new_wasm_hash, expected_schema_version, migration_id)`:

1. Schema-range check
2. Dispatch `migration_id` in `migration.rs` (routines shipped in **this** WASM)
3. On success, shared WASM-swap primitive with `LastUpgradeMigrated = true`
   when the routine touched storage (a no-op migration stays reversible)
4. On any `Err`, Soroban aborts the invoke — storage byte-identical, no swap

**Bound:** `MAX_MIGRATION_STORAGE_TOUCHES = 64`. Planned work above the cap
returns `MigrationFailed` before further touches (the error enum is capped at
50 variants, so the bound shares the migration-failure code).

**Resumability (v1 out of scope):** Migrations that cannot fit in one call
need a multi-call state machine (cursor + checkpoint keys). Document the
limitation; do not ship a half-built resumable runner in v1.

### Option B — Post-upgrade `migrate()` in a second transaction

Not atomic from the operator's point of view; rejected for the Wave's
safety bar.

---

## Decision

Adopt Option A. Interaction with rollback (#83): if `LastUpgradeMigrated`,
`rollback_upgrade` returns `UpgradeNotReversible`.

---

## Consequences

- **Positive:** Reusable, auditable migration scaffolding for sibling issues.
- **Negative:** Migration code for schema N→N+1 must be present in the WASM
  that performs the call (typically a bridge build that understands both
  layouts), then the new WASM is installed.
- **Follow-up:** Resumable multi-call migrations when a real oversized
  migration is designed.

## Upgrade snapshot capture contract

Before the WASM swap executes, `upgrade()` and `upgrade_and_migrate()` call
`UpgradeSnapshot::capture_and_store`. The snapshot records exactly three
fields:

| Field | Source |
|---|---|
| `wasm_hash` | The hash of the currently-installed WASM (`StorageClient::get_wasm_hash`) |
| `schema_version` | The on-chain schema version at call time (`StorageClient::get_schema_version`) |
| `captured_at_ledger` | The current ledger sequence (`env.ledger().sequence()`) |

No other state is captured. The snapshot is written to instance storage before
the WASM swap so it survives into the new binary.

### Schema version comparison

`compare_schema_versions(env, manifest, from_version, to_version)` returns a
[`SchemaDiff`] listing every manifest entry introduced strictly after
`from_version` and up to and including `to_version`. Callers should check the
returned `empty` flag:

- **`empty == true`** — no additive changes are recorded in the range; the
  diff is informational ("no structural changes between these versions") and is
  not an error.
- **`empty == false` and the diff is compatible** — proceed; the manifest
  entries describe what the new WASM must handle.
- **Incompatible diff** — the caller must abort the upgrade and return an
  appropriate error (e.g. `SchemaVersionMismatch`) before swapping the WASM.
  Under Soroban's transactional model, any `Err` return before the swap leaves
  storage byte-identical to the pre-call state.

For the rules that govern when a diff is considered compatible or
incompatible, see [ADR-0006](./0006-schema-compat-range.md). For the guard
that prevents an operator from supplying the wrong expected version, see
[ADR-0003](./0003-upgrade-schema-version-guard.md).

## References

- `src/migration.rs`, `src/lib.rs` — `upgrade_and_migrate`, `UpgradeSnapshot`
- `src/test_upgrade_safety.rs` — atomic revert test
- [ADR-0003](./0003-upgrade-schema-version-guard.md) — schema-version guard
- [ADR-0006](./0006-schema-compat-range.md) — compatibility range rules
