# ADR-0004: Guardian-quorum emergency admin revocation

Status: Proposed (needs maintainer sign-off on threshold and vacant-state operations)

## Context
ADR-0002's two-step transfer assumes a cooperative admin. A compromised admin
key needs a break-glass path. Guardians (see `guardian_pause`) already exist.

## Decision
- `set_guardians` / `set_guardian_threshold` (admin) configure guardians and M.
- `revoke_admin_emergency(approvers)` requires M distinct guardians' auth.
  One short of M is rejected with `QuorumNotMet`.
- Precondition: a guardian must be configured. When the guardian slot is empty
  (no guardians set), `require_guardian` returns the existing not-set error and
  the revoke entry point short-circuits before emitting any event or writing
  storage, so a revocation never reports success without changing state.
- On success: admin and pending admin are removed, the contract is paused, an
  `EventAdminRevokedEmergency` event is emitted.
- "Admin vacant" state: all admin-gated entry points fail with `AdminVacant`.
  Still callable: `guardian_pause`, read-only queries, `heartbeat`.
  `register_callback` is blocked by the pause; status transitions use
  `get_admin` and fail closed.

## Consequences
- Accepted trust assumption: colluding guardians can revoke a genuine admin.
- Bootstrap of a new admin is a follow-up issue (suggested: guardian-quorum
  `bootstrap_admin(new_admin)` gated on the vacant flag, with a timelock).

## Threat model entry (see `THREAT_MODEL.md`)

### Guardian emergency admin revocation

- **Threat:** An attacker who compromises the admin key (or a quorum of
guardian keys) abuses the guardian revocation path to seize or deny control of
the contract.
- **Who can call revocation:** Only the guardian role can invoke
`revoke_admin_emergency`; `require_guardian` in `guardian_revocation.rs`
gates the entry point and `revoke_guardian` performs the state transition.
Guardians and the threshold M are configured by the admin via
`set_guardians` / `set_guardian_threshold` in `src/admin.rs`. A caller without
M distinct guardian approvals is rejected with `QuorumNotMet`; when no
guardians are configured, `require_guardian` returns the not-set error and the
path short-circuits before any event or storage write.
- **What a guardian attacker can do:** With M colluding guardian keys, an
attacker can revoke a genuine admin, remove the pending admin, and pause the
contract, emitting `EventAdminRevokedEmergency`. This is the accepted
break-glass trust assumption.
- **What a guardian attacker cannot do:** A guardian cannot unilaterally
revoke without meeting the M-of-N quorum, cannot bypass `require_guardian`,
cannot mint a new admin (bootstrap is a separate, not-yet-implemented path),
and cannot perform admin-gated actions once the contract is vacant — those
fail closed with `AdminVacant`.
- **Rotation / removal:** Guardians and the threshold are rotated or removed
only by the admin through `set_guardians` / `set_guardian_threshold` in
`src/admin.rs`. After an emergency revocation the admin is vacant, so guardian
rotation is blocked until a new admin is bootstrapped.
- **Mitigation:** M-of-N guardian quorum, fail-closed vacant state, pause on
revocation, and the `EventAdminRevokedEmergency` audit event.
- **Residual risk:** Colluding guardians can revoke a genuine admin; there is
currently no timelock or challenge window on revocation, and no implemented
bootstrap path to restore an admin after a vacant state. See
`docs/adr/0004-guardian-emergency-admin-revocation.md`.
