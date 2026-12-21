# Quarantine restoration history

This file tracked tests temporarily gated during the #176–#197 merge recovery.
All `#[cfg(quarantine)]` gates were removed when the restoration wave closed,
so the tracker itself is retired; this page now records what that recovery
left behind, so the next person does not have to rediscover it.

## Restored by the #624–#627 wave

- `src/lib.rs`, `src/types.rs`, `src/storage.rs`, `src/validation.rs`,
  `src/admin.rs`, `src/migration.rs` and `src/relay_signer.rs` were rewritten as
  one coherent module tree (the Wave 2 merge had replaced `lib.rs`, `types.rs`
  and `storage.rs` wholesale, and the branch additionally carried leaked prose
  in `lib.rs` plus duplicated blocks in `events.rs` and `migration.rs`).
- `src/events.rs` again exposes the topic constants, payload structs, free emit
  helpers and the documented `EventEmitter` / `ContractEventEmitter` traits;
  the upgrade rollback event (`rollback`) is catalogued in `EVENTS.md`, the
  conformance manifest and the consumer guide.
- The entry points the open issues depend on are back: the relay signer set and
  threshold (with the #624 empty-set guard), batch ingestion, disputes,
  forwarding routes, per-anchor ceilings, the timelocked upgrade lifecycle,
  `upgrade_and_migrate`, `rollback_upgrade` and the post-upgrade self-check.
- `src/tests_auth_adversarial.rs` and `src/schema_ci.rs` are populated again;
  `src/bin/compare_schema_versions.rs` exists so the package's `[[bin]]`
  target resolves.

## Still unreconciled (tracked findings, not regress)

These modules predate the restored module tree and still reference APIs that
no longer exist in it. They are declared in `src/lib.rs` so the tree stays
intact, but they will not compile until each listed mismatch is resolved or the
module is regenerated against the current surface:

| File | Outstanding mismatches |
|------|------------------------|
| `src/tests_state_machine.rs` | Uses `TransactionClient`, `initialize(admin)` (single argument), `create_transaction`, `set_relay`; the restored surface names these `SynapseCoreContractClient`, `initialize(admin, relay)`, `register_callback(CallbackPayload)` and `set_relay_signer(Address)`. |
| `src/test_events_conformance.rs` | Uses `Callback { id, target }` batch items, `batch_register_callback(Vec<Callback>)`, `upgrade_finalize`, `raise_dispute`, `initialize(admin)`, `register_transaction`, and drift-fixture helpers (`EventEntry`, `Report`, `check_conformance`) that are not defined anywhere in the tree. |
| `src/test_dispute_queue.rs` | Uses `initialize(admin)` and `create_transaction`; merge/dispute coverage otherwise maps onto the restored entry points. |
| `src/bench_events.rs` (payload literal) | Constructs `crate::types::Transaction` without the `relay_signer` / `merged_into` fields the restored record carries. |
| `src/bench_resources.rs` | Imports `CallbackRegistry`/`CallbackRegistryClient`, which no contract struct provides. |
| `src/tests.rs`, `src/test_recovery.rs` (fragments) | Call `merge_duplicate_transactions(a, b)` (two arguments where the restored entry point takes `(primary, duplicate, caller, reason)`), and assert typed errors from `try_get_transaction` / `try_admin` / `try_get_param` / `try_get_anchor_tier` / `try_compute_effective_fee` / `try_get_transactions_by_status` / `try_batch_register_callback` even though the restored getters return values directly and validate/ceil/budget failures abort the invocation, so those failures surface as host errors rather than `Err(Ok(ContractError::…))`. |
| `src/test_wave2.rs`, `src/test_upgrade_safety.rs` (setup fragments) | Historical three-argument `initialize(admin, relay, wasm_hash)` call sites; the restored `initialize` takes `(admin, relay)` and seeds the installed-WASM hash itself. |

## Docs that still describe uncatalogued topics

EVENTS.md §2 deliberately leaves the Wave 2 topics `param`, `bonded`,
`unbondrq`, `unbondcl`, `slashed`, `tierset` and `rebate` uncatalogued, exactly
as enumerated by the snapshot suite's `UNCATALOGUED_TOPICS`, so that adding or
removing one stays a reviewed change. Catalogue them together with their
manifest entries and snapshot fixtures before subscribers rely on them.
