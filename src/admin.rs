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

use soroban_sdk::{Address, Env, Vec};

use crate::types::{ContractError, DataKey};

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

/// Requires that `caller` is the emergency guardian (pure guard, pre-loaded identity).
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
/// `caller` via `require_auth()` and then compares it against the pre-loaded
/// `guardian` option. Returns [`ContractError::NotGuardian`] when the caller
/// is authenticated but is not the guardian.
///
/// The guardian role is deliberately narrow: it can only *revoke/replace* the
/// admin in an emergency, never grant itself unrelated admin powers. This
/// helper only proves the caller is the guardian; the entry point that uses it
/// is responsible for restricting the action to revocation.
///
/// For tests and entry points that have not already loaded the guardian from
/// storage, use [`require_guardian`] instead.
///
/// # Errors
/// - [`ContractError::NotGuardian`] — caller is not the guardian.
pub fn require_guardian(
    _env: &soroban_sdk::Env,
pub fn check_guardian(
    _env: &Env,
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

// ── Storage-aware convenience wrappers (issue #596) ──────────────────────────
//
// The helpers below read the stored identity from instance storage directly.
// Test code and entry points that do not already hold a loaded `Option<Address>`
// can use these instead of a manual storage read + guard call.

/// Store `guardian` as the emergency guardian in instance storage.
pub fn set_guardian(env: &Env, guardian: &Address) {
    env.storage().instance().set(&DataKey::Guardian, guardian);
}

/// Require that `caller` is the stored emergency guardian.
///
/// Reads the guardian from instance storage. Returns
/// [`ContractError::Unauthorized`] when the caller is not the guardian.
///
/// # Errors
/// - [`ContractError::Unauthorized`] — caller is not the guardian.
pub fn require_guardian(env: &Env, caller: &Address) -> Result<(), ContractError> {
    caller.require_auth();
    let stored: Option<Address> = env.storage().instance().get(&DataKey::Guardian);
    match stored {
        Some(ref g) if g == caller => Ok(()),
        _ => Err(ContractError::Unauthorized),
    }
}

/// Build a diagnostic payload listing the expected guardian address.
///
/// Returns a [`Vec<Address>`] containing exactly the expected guardian so
/// callers can assert the address is surfaced in the error context (e.g.
/// `expected.contains(&guardian)`).
pub fn guardian_error_message(env: &Env, expected_guardian: &Address) -> Vec<Address> {
    let mut v = Vec::new(env);
    v.push_back(expected_guardian.clone());
    v
}

/// Revoke the emergency guardian. Only the current guardian may call this.
///
/// Removes the guardian from instance storage. Returns
/// [`ContractError::Unauthorized`] when `caller` is not the current guardian.
///
/// # Errors
/// - [`ContractError::Unauthorized`] — caller is not the guardian.
pub fn revoke_guardian(env: &Env, caller: &Address) -> Result<(), ContractError> {
    caller.require_auth();
    let stored: Option<Address> = env.storage().instance().get(&DataKey::Guardian);
    match stored {
        Some(ref g) if g == caller => {
            env.storage().instance().remove(&DataKey::Guardian);
            Ok(())
        }
        _ => Err(ContractError::Unauthorized),
    }
}

/// Propose `new_admin` as the pending admin. Only `current_admin` may call this.
///
/// Stores `new_admin` as the pending admin in instance storage. Any previously
/// pending proposal is overwritten.
///
/// # Errors
/// - [`ContractError::NotAdmin`] — `current_admin` is not the stored admin.
pub fn propose_admin(
    env: &Env,
    current_admin: &Address,
    new_admin: &Address,
) -> Result<(), ContractError> {
    current_admin.require_auth();
    let stored: Option<Address> = env.storage().instance().get(&DataKey::Admin);
    match stored {
        Some(ref a) if a == current_admin => {}
        _ => return Err(ContractError::NotAdmin),
    }
    env.storage().instance().set(&DataKey::PendingAdmin, new_admin);
    Ok(())
}

/// Accept a pending admin transfer. Only the pending nominee may call this.
///
/// Promotes `caller` to admin and clears the pending-admin slot so the
/// transfer cannot be accepted a second time. Returns
/// [`ContractError::NotPendingAdmin`] when no transfer is pending or when
/// `caller` is not the pending nominee.
///
/// # Errors
/// - [`ContractError::NotPendingAdmin`] — no pending transfer, or caller is
///   not the pending admin.
pub fn accept_admin_transfer(env: &Env, caller: &Address) -> Result<(), ContractError> {
    caller.require_auth();
    let pending: Option<Address> = env.storage().instance().get(&DataKey::PendingAdmin);
    match pending {
        Some(ref p) if p == caller => {
            env.storage().instance().set(&DataKey::Admin, caller);
            env.storage().instance().remove(&DataKey::PendingAdmin);
            Ok(())
        }
        _ => Err(ContractError::NotPendingAdmin),
    }
}
