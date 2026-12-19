# Contract Error Codes

This document is the companion reference for the structured error surface
exposed by `ContractError` in `src/types.rs`. It enumerates every error code
together with its intended off-chain handling guidance so a relay service can
triage failed calls without pattern-matching on human-readable strings.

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
| 6 | `DisputeClosed` | `State` | no | no | Operation attempted against a closed dispute. |
| 7 | `StateConflict` | `State` | yes | no | Transient state mismatch; safe to retry. |
| 8 | `Internal` | `Internal` | no | yes | Invariant violation; requires investigation. |
| 9 | `NotAdmin` | `Auth` | no | yes | Caller failed the `require_admin` guard. Added by issue #483 to give each admin guard its own distinguishable error code. |
| 10 | `NotRelayOrAdmin` | `Auth` | no | yes | Caller is neither relay signer nor admin (`require_relay_or_admin`). Added by issue #483. |
| 11 | `NotPendingAdmin` | `Auth` | no | yes | Caller is not the pending admin (`require_pending_admin`). Added by issue #483. |
| 12 | `NotGuardian` | `Auth` | no | yes | Caller is not the emergency guardian (`require_guardian`). Added by issue #483. |
| 13 | `TreasuryReadError` | `Internal` | no | yes | Treasury balance could not be read from storage during a withdrawal; the withdrawal was aborted. Added by issue #481. |
| 14 | `NoPendingAdmin` | `State` | no | no | `require_pending_admin` was called but no admin transfer is in flight. Distinct from `NotPendingAdmin`, which means a transfer is pending but the caller is not the pending admin. Added by issue #542. |

## Issue coverage

The four issues this contract implements map onto the codes above:

- **#469** — distinct, documented admin-guard codes: `NotAdmin`, `NotRelayOrAdmin`,
  `NotPendingAdmin`, `NotGuardian` (replacing a single generic auth error).
- **#470** — read-only `get_pause_state` query so callers can read the pause
  flag and reason before submitting; `ContractPaused` is the rejection code.
- **#471** — `TagLimitExceeded` carries no count itself (Soroban errors are
  codes, not data); the supplied count and the limit travel in the `taglimit`
  event emitted alongside the error.
- **#472** — `ZeroAmount` is the dedicated, documented code for zero-amount
  rejections on both the transfer and treasury-withdrawal paths.
- **#542** — `NoPendingAdmin` distinguishes "no admin transfer in flight" from
  `NotPendingAdmin` ("wrong caller for the pending transfer") in
  `require_pending_admin`.

## Error-code budget

Soroban caps a `#[contracterror]` enum at 50 variants. This contract stays well
within that budget (13 variants); new variants must continue to fit and must be
added to this table in the same change.
