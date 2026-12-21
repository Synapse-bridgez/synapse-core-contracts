# Contract Error Codes

This document is the companion reference for the structured, machine-parseable
diagnostic surface exposed by `ContractError` in `src/types.rs`. It enumerates
every error code together with the intended off-chain handling guidance so that
the relay service in `synapse-core` can triage failed calls without
pattern-matching on human-readable strings.

## Structured diagnostic shape

Every `ContractError` variant carries a stable numeric code and a small set of
well-typed context fields (never free-text). The code is exposed via
`ContractError::code()` and the context via `ContractError::context()`, both of
which return values that are safe to serialize and parse off-chain.

| Field | Type | Meaning |
| --- | --- | --- |
| `code` | `u32` | Stable numeric identifier for the variant. Never reused or renumbered. |
| `context` | `ErrorContext` | Small, non-sensitive, well-typed detail describing the failure. |

`ErrorContext` is a fixed-shape struct so that consumers can decode it without
variant-specific branching:

| Field | Type | Meaning |
| --- | --- | --- |
| `category` | `ErrorCategory` | Coarse classification used for routing. |
| `retry_safe` | `bool` | Whether the same call may be retried unchanged. |
| `alert_worthy` | `bool` | Whether the failure should page an operator. |
| `subject` | `u32` | Identifier of the affected entity (e.g. dispute id, proposal id); `0` when not applicable. |

## Handling guidance

`retry_safe` and `alert_worthy` are the two flags the relay service should key
its triage on:

- **retry-safe** — the call may be re-submitted unchanged (transient or
  ordering-related failure).
- **alert-worthy** — the failure indicates a condition an operator must
  investigate (invariant violation, authorization failure, or corruption).

Routine, non-retry-safe, non-alert-worthy failures should be dropped.

## Error code reference

| Code | Variant | Category | Retry-safe | Alert-worthy | Notes |
| --- | --- | --- | --- | --- | --- |
| 1 | `Unauthorized` | `Auth` | no | yes | Caller failed an authorization check. |
| 2 | `NotFound` | `Lookup` | no | no | Referenced entity does not exist. |
| 3 | `InvalidInput` | `Validation` | no | no | Arguments failed validation. |
| 4 | `AlreadyExists` | `Validation` | no | no | Entity already present; drop the call. |
| 5 | `InsufficientFunds` | `Funds` | no | yes | Balance too low to satisfy the operation. |
| 6 | `DisputeClosed` | `Dispute` | no | no | Operation attempted against a closed dispute. |
| 7 | `StateConflict` | `State` | yes | no | Transient state mismatch; safe to retry. |
| 8 | `Internal` | `Internal` | no | yes | Invariant violation; requires investigation. |
| 9 | `ContractPaused` | `State` | no | no | Ingestion and mutation are halted by the emergency pause. |
| 10 | `AmountCeilingExceeded` | `Validation` | no | no | Amount exceeds the applicable (global or per-anchor) ceiling. |
| 11 | `BatchBudgetExceeded` | `Validation` | no | no | Batch exceeds its conservative resource budget (#173). |
| 12 | `SnapshotUnavailable` | `Internal` | no | yes | Pre-upgrade snapshot could not be captured (#625). |
| 13 | `SignerSetEmpty` | `State` | no | yes | Relay signer set is empty, so no threshold can apply (#624). |
| 14 | `WithdrawalProposalMismatch` | `Auth` | no | yes | Withdrawal restated different terms than the recorded proposal. |
| 15 | `WithdrawalCapExceeded` | `Funds` | no | yes | Withdrawal would exceed the per-epoch treasury cap (ADR-0008). |

> The table above is kept in lockstep with the `ContractError` enum by the
> completeness test in `src/lib.rs`, which enumerates every variant and asserts
> that each exposes a code, a category, and the two triage flags. Any new
> variant added to the enum must be reflected here and in that test.

## Error-code budget (Soroban's 50-variant cap)

Soroban caps a `#[contracterror]` enum at **50 cases**. The pre-squash feature
set needed **61** conceptually distinct errors, so `ContractError` remains a
*consolidation* of those concepts: **15** actual variants (codes 1–15 above),
each conceptually distinct failure mapping onto exactly one of them. This
section is the canonical mapping from "conceptually distinct error" to "actual
variant" and explains every merge decision. The authoritative decision record
lives in `DECISIONS.md` under the existing "Error-code budget" header; this
table is the operational companion.

### Merge rules

1. **Category is preserved.** Every merge keeps the operationally meaningful
distinction between *invalid input* (`Validation`), *not authorized* (`Auth`),
and *state machine forbids this* (`State`). Off-chain callers can always route
on `ErrorCategory`.
2. **Detail moves to events.** Where two conceptually-different errors share a
variant, the disambiguating detail (which entry point, which transition) is
emitted in the corresponding event, not encoded as a separate variant.
3. **Codes are stable.** A merged concept keeps the code of the variant it maps
onto; folded concepts are never renumbered.

### Consolidation map (61 concepts → 15 variants)

Folded concepts surface in code as **associated-const aliases** of their
consolidated variant (declared at the bottom of `src/types.rs`), so call sites
keep using the precise name — including in `match` patterns and in
`Err(Ok(ContractError::…))` test assertions — while the on-chain code space
stays within the cap. The alias list is the code-level mirror of this table;
keep the two in lockstep.

| Concept(s) folded | Actual variant | Category | Rationale |
| --- | --- | --- | --- |
| `Unauthorised`, `NotAuthorized`, `NotRelaySigner`, `WithdrawalNotRelaySigner` | `Unauthorized` | `Auth` | Same authorization-failure category; the entry point and its event carry the detail. |
| `NotInitialised` / `NotInitialized`, `TransactionNotFound`, `ParamNotFound`, `AnchorTierNotFound`, `NoPendingUnbond`, `NoPendingWithdrawal`, `NoPendingAdminTransfer`, `NoPendingChange`, `NothingToRollback`, `UnknownMigration` | `NotFound` | `Lookup` | Nothing to act on; drop the call. |
| `InvalidPayload`, `StringTooLong`, `InvalidStellarAccount`, `InvalidAssetCode`, `InvalidAssetIssuer`, `InvalidAmount`, `MissingIdempotencyKey`, `InvalidParamName`, `InvalidParamValue`, `InvalidTierLabel`, `InvalidRebateBps`, `InvalidBatchSize`, `InvalidDelay`, `InvalidThreshold`, `InvalidPageLimit`, `InvalidAdminNominee`, `InvalidWithdrawalAmount`, `InvalidBondAmount`, `InvalidSlashEvidence`, `MergeSelf`, `SchemaVersionMismatch`, `InvalidSchemaCompatRange` | `InvalidInput` | `Validation` | All are caller-supplied arguments that failed validation. |
| `AlreadyInitialised` / `AlreadyInitialized`, `DuplicateRequest`, `DuplicateSettled`, `SignerAlreadyExists`, `UnbondAlreadyPending`, `AlreadyMerged` | `AlreadyExists` | `Validation` | Same "entity already present" category; init is just another entity. |
| `InsufficientBond`, `InsufficientTreasuryBalance` | `InsufficientFunds` | `Funds` | Balance too low for the requested operation. |
| `InvalidStatusTransition`, `CannotCancel`, `AlreadyCancelled`, `RetryLimitExceeded`, `TimelockNotElapsed`, `TimelockRequired`, `UnbondDelayNotElapsed`, `QuorumNotMet`, `UpgradeNotReversible` | `StateConflict` | `State` | The state machine forbids this; ordering-related folds are retry-safe. |
| `SelfCheckFailed`, `MigrationFailed`, `ArithmeticOverflow`, `TreasuryNotConfigured` | `Internal` | `Internal` | Invariant violation; alert-worthy. |
| `WithdrawalProposalMismatch` (kept first-class) | `WithdrawalProposalMismatch` | `Auth` | Distinct alert-worthy signal for a substituted treasury proposal (ADR-0008); not folded, because paging on it is a compensating control for R-06. |
| `WithdrawalCapExceeded` (kept first-class) | `WithdrawalCapExceeded` | `Funds` | Distinct per-epoch-cap breach (ADR-0008); needed separately from a plain balance shortfall. |
| `SignerSetEmpty` (new, #624) | `SignerSetEmpty` | `State` | A threshold configured over an empty effective signer set (legacy one-of-one fallback included) is unusable and indicates missing or destroyed signer storage; alert-worthy, not retry-safe. |
| `SnapshotUnavailable` (new, #625) | `SnapshotUnavailable` | `Internal` | Pre-upgrade snapshot capture failed because the live WASM hash or recorded schema version is unavailable (ADR-0005); fail closed before any upgrade attempt, and page an operator. |

All other concepts map 1:1 to their own variant. The result is a single
`ContractError` enum with **15 variants**, asserted at compile time by the
variant-count guard in `src/types.rs` (`CONTRACT_ERROR_VARIANT_COUNT <=
MAX_CONTRACT_ERROR_VARIANTS`) so a future PR cannot silently regress past the
50-case cap; `src/lib.rs`'s completeness test additionally fails if a variant
is missing from the table above.

## Coordination

This document describes the contract-side structured-error surface only. The
actual off-chain error-handling and alerting logic that consumes it lives in
`synapse-core` and is owned by the relay service team; wiring the relay's
triage logic to `code()` / `context()` is a direct coordination item for that
team.
