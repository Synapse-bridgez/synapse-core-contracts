# Error Codes

This document lists the contract error codes returned by the storage upgrade restoration module.

## Soroban error shape

`ContractError` is a `#[contracterror]` enum: every variant is a stable numeric
code (its `#[repr(u32)]` discriminant) exposed to callers as a Soroban
contract error. Callers dispatch on the code; human-readable detail that does
not fit in a code (e.g. a supplied count) is emitted in an event, not encoded
in the error.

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
| 9 | `NotAdmin` | `Auth` | no | yes | Caller failed the `require_admin` guard. Added by issue #483 to give each admin guard its own distinguishable error code. |
| 10 | `NotRelayOrAdmin` | `Auth` | no | yes | Caller is neither relay signer nor admin (`require_relay_or_admin`). Added by issue #483. |
| 11 | `NotPendingAdmin` | `Auth` | no | yes | Caller is not the pending admin (`require_pending_admin`). Added by issue #483. |
| 12 | `NotGuardian` | `Auth` | no | yes | Caller is not the emergency guardian (`require_guardian`). Added by issue #483. |
| 13 | `TreasuryReadError` | `Internal` | no | yes | Treasury balance could not be read from storage during a withdrawal; the withdrawal was aborted. Added by issue #481. |
| 14 | `TreasuryWithdrawFailed` | `Funds` | no | yes | Treasury withdrawal could not be completed; the transfer was aborted. |
| 15 | `GuardianRevocationFailed` | `State` | no | yes | Guardian revocation could not be applied; the guardian remains active. |
| 14 | `InvalidTag` | `Validation` | no | no | A tag supplied to `validate_tags` was rejected. The variant now carries the offending tag string as its payload (`InvalidTag(String)`), so callers can identify exactly which entry in a batch failed instead of receiving a generic code. Added by issue #566. |
| 14 | `InvalidTagCharacter` | `Validation` | no | no | A tag contained a byte outside printable ASCII (0x20–0x7E), e.g. a control character or non-ASCII UTF-8 byte. Added by issue #551. |
| 14 | `NoPendingAdmin` | `State` | no | no | `require_pending_admin` was called but no admin transfer is in flight. Distinct from `NotPendingAdmin`, which means a transfer is pending but the caller is not the pending admin. Added by issue #542. |

## Issue coverage

The four issues this contract implements map onto the codes above:

Soroban caps a `#[contracterror]` enum at **50 cases**. The pre-squash feature
set needed **61** conceptually distinct errors, so `ContractError` remains a
*consolidation* of those concepts: **15** actual variants (codes 1–15 above),
each conceptually distinct failure mapping onto exactly one of them. This
section is the canonical mapping from "conceptually distinct error" to "actual
variant" and explains every merge decision. The authoritative decision record
lives in `DECISIONS.md` under the existing "Error-code budget" header; this
table is the operational companion.
- **#469** — distinct, documented admin-guard codes: `NotAdmin`, `NotRelayOrAdmin`,
  `NotPendingAdmin`, `NotGuardian` (replacing a single generic auth error).
- **#470** — read-only `get_pause_state` query so callers can read the pause
  flag and reason before submitting; `ContractPaused` is the rejection code.
- **#471** — `TagLimitExceeded` carries no count itself (Soroban errors are
  codes, not data); the supplied count and the limit travel in the `taglimit`
  event emitted alongside the error.
- **#472** — `ZeroAmount` is the dedicated, documented code for zero-amount
  rejections on both the transfer and treasury-withdrawal paths.
- **#566** — `InvalidTag` now carries the offending tag string as a payload so
  `validate_tags` callers can surface which tag was rejected.
- **#551** — `InvalidTagCharacter` rejects tags containing bytes outside
  printable ASCII (0x20–0x7E) so they cannot render as replacement glyphs.
- **#542** — `NoPendingAdmin` distinguishes "no admin transfer in flight" from
  `NotPendingAdmin` ("wrong caller for the pending transfer") in
  `require_pending_admin`.

## Error-code budget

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
Soroban caps a `#[contracterror]` enum at 50 variants. This contract stays well
within that budget (15 variants); new variants must continue to fit and must be
within that budget (13 variants); new variants must continue to fit and must be
added to this table in the same change.
| Code | Variant | Description |
| --- | --- | --- |
| 1 | `NoSignersRegistered` | `quorum_met` was called but no relay signers have been registered in the signer set. |
| 2 | `ThresholdNotSet` | `quorum_met` was called but the relay threshold has not been configured. |
| 3 | `InsufficientSigners` | The relay signer set did not reach the required threshold. The error includes the count of valid signers and the required threshold. |
