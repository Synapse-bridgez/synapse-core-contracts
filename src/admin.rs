//! Role-based access-control guards.
//!
//! Each guard authenticates the caller via `require_auth()` and then verifies a
//! specific role. Per issue #469, every guard returns a *distinct*
//! `ContractError` code so a caller (or assistive tech reading the message)
//! can tell which precondition failed without reading source.
//!
//! # Fix for issue #595
//!
//! `require_guardian` previously returned `Ok(())` regardless of whether the
//! caller was actually the guardian. The fix adds the identity check
//! (`caller != guardian`) before returning success, so a non-guardian caller
//! receives `ContractError::NotGuardian` as documented.
//! The helpers take already-loaded [`Address`] values so they carry no
//! storage-tier assumptions; callers read the stored identities via
//! `storage.rs` and pass them in. Ordering is preserved: the caller is
//! authenticated first (`require_auth()`), then compared against the stored
//! identity, so an unauthenticated caller fails with the guard's own distinct
//! error code — callers can tell exactly which guard failed.
//!
//! ## Distinct error codes (issue #483)
//!
//! Each guard now returns its own error variant rather than the shared
//! [`ContractError::NotAuthorized`]:
//!
//! | Guard                   | Failure error                                |
//! |-------------------------|----------------------------------------------|
//! | [`require_admin`]       | [`ContractError::NotAdmin`]                  |
//! | [`require_relay_or_admin`] | [`ContractError::NotRelayOrAdmin`]        |
//! | [`require_pending_admin`]  | [`ContractError::NotPendingAdmin`]        |
//! | [`require_guardian`]    | [`ContractError::NotGuardian`]               |
//!
//! These variants are documented in `docs/error-codes.md`.

use soroban_sdk::Address;

use crate::types::ContractError;

/// Require that `caller` is the current admin and has authorised the call.
///
/// Returns `ContractError::NotAdmin` when the caller is authenticated but is
/// not the admin.
pub fn require_admin(caller: &Address, admin: &Address) -> Result<(), ContractError> {
/// Authenticates `caller` via `require_auth()` and then compares it against
/// `admin`. Returns [`ContractError::NotAdmin`] when the caller is
/// authenticated but is not the admin.
///
/// # Errors
/// - [`ContractError::NotAdmin`] — caller is authenticated but is not the admin.
pub fn require_admin(
    _env: &soroban_sdk::Env,
    caller: &Address,
    admin: &Address,
) -> Result<(), ContractError> {
    caller.require_auth();
    if caller != admin {
        return Err(ContractError::NotAdmin);
    }
    Ok(())
}

/// Requires that `caller` is the relay signer or the admin.
///
/// Returns `ContractError::NotRelayOrAdmin` when the caller matches neither.
/// Authenticates `caller` exactly once via `require_auth()`, then accepts the
/// call if the caller matches either identity. A caller that is both admin and
/// relay signer passes exactly once. Returns [`ContractError::NotRelayOrAdmin`]
/// when the caller is authenticated but matches neither identity.
///
/// # Errors
/// - [`ContractError::NotRelayOrAdmin`] — caller is neither the relay signer
///   nor the admin.
pub fn require_relay_or_admin(
    caller: &Address,
    admin: &Address,
    relay_signer: &Address,
) -> Result<(), ContractError> {
    caller.require_auth();
    if caller != admin && caller != relay_signer {
        return Err(ContractError::NotRelayOrAdmin);
    }
    Ok(())
}

/// Requires that `caller` is the pending admin.
///
/// Returns `ContractError::NotPendingAdmin` otherwise.
/// Used by the two-step admin transfer's accept step. Authenticates `caller`
/// via `require_auth()` and then compares it against `pending_admin`. Returns
/// [`ContractError::NoPendingAdmin`] when no admin transfer is in flight, and
/// [`ContractError::NotPendingAdmin`] when a transfer is pending but the caller
/// is not the pending admin.
///
/// # Errors
/// - [`ContractError::NoPendingAdmin`] — no admin transfer is pending.
/// - [`ContractError::NotPendingAdmin`] — caller is not the pending admin.
pub fn require_pending_admin(
    caller: &Address,
    pending_admin: &Option<Address>,
) -> Result<(), ContractError> {
    caller.require_auth();
    let pending_admin = match pending_admin {
        Some(pending_admin) => pending_admin,
        None => return Err(ContractError::NoPendingAdmin),
    };
    if caller != pending_admin {
        return Err(ContractError::NotPendingAdmin);
    }
    Ok(())
}

/// Requires that `caller` is the emergency guardian.
///
/// Returns `ContractError::NotGuardian` when the caller is not the guardian.
///
/// # Fix (#595)
///
/// Previously this function called `require_auth()` but omitted the identity
/// check, so any authenticated caller could act as guardian. The check
/// `caller != guardian` now gates the success path.
pub fn require_guardian(caller: &Address, guardian: &Address) -> Result<(), ContractError> {
/// Used by the guardian emergency admin revocation entry point described in
/// `docs/adr/0004-guardian-emergency-admin-revocation.md`. Authenticates
/// `caller` via `require_auth()` and then compares it against `guardian`.
/// Returns [`ContractError::NotGuardian`] when the caller is authenticated
/// but is not the guardian.
///
/// The guardian role is deliberately narrow: it can only *revoke/replace* the
/// admin in an emergency, never grant itself unrelated admin powers. This
/// helper only proves the caller is the guardian; the entry point that uses it
/// is responsible for restricting the action to revocation.
///
/// # Errors
/// - [`ContractError::NotGuardian`] — caller is not the guardian.
pub fn require_guardian(
    _env: &soroban_sdk::Env,
    caller: &Address,
    guardian: &Option<Address>,
) -> Result<(), ContractError> {
    let guardian = match guardian {
        Some(guardian) => guardian,
        None => return Err(ContractError::NotGuardian),
    };
    caller.require_auth();
    if caller != guardian {
        return Err(ContractError::NotGuardian);
    }
    Ok(())
}
