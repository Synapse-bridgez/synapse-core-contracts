//! Thin, documented wrappers around the relay-signer storage surface.
//!
//! The durable logic — the ADR-0004 signer set with its one-of-one legacy
//! fallback, the threshold guard added by issue #624, and the
//! temporary-storage approval counting — lives in `src/storage.rs`. This
//! module is the call-shaped surface the entry points in `src/lib.rs` use, so
//! each privileged operation pairs its authentication check (from
//! `src/admin.rs`) with exactly one storage mutation and exactly one event.

use soroban_sdk::{Address, Env};

use crate::admin;
use crate::events::EventEmitter;
use crate::storage::StorageClient;
use crate::types::{ContractError, RelaySignerSet};

/// Append `new_signer` to the N-of-M relay-signer set (admin-gated).
///
/// Emits the `rs_add` event only after the membership write succeeded;
/// duplicates are rejected with the consolidated already-exists error rather
/// than silently no-op'ing.
pub fn add_relay_signer(
    env: &Env,
    caller: &Address,
    new_signer: &Address,
) -> Result<(), ContractError> {
    let admin = StorageClient::get_admin(env).ok_or(ContractError::NotInitialised)?;
    admin::require_admin(env, caller, &admin)?;
    StorageClient::add_relay_signer(env, new_signer)?;
    EventEmitter::relay_signer_added(env, &admin, new_signer);
    Ok(())
}

/// Remove `signer` from the N-of-M relay-signer set (admin-gated).
///
/// Removing the last member is refused with [`ContractError::SignerSetEmpty`],
/// the same typed guard issue #624 added to the threshold setter: an empty
/// set can never form a quorum.
pub fn remove_relay_signer(
    env: &Env,
    caller: &Address,
    signer: &Address,
) -> Result<(), ContractError> {
    let admin = StorageClient::get_admin(env).ok_or(ContractError::NotInitialised)?;
    admin::require_admin(env, caller, &admin)?;
    StorageClient::remove_relay_signer(env, signer)?;
    EventEmitter::relay_signer_removed(env, &admin, signer);
    Ok(())
}

/// Configure the N-of-M approval threshold (admin-gated).
///
/// Issue #624: the guard lives in the storage setter and rejects the
/// configuration with [`ContractError::SignerSetEmpty`] whenever the effective
/// signer set — including the one-of-one legacy fallback — is empty, and with
/// the invalid-input code for a zero or larger-than-the-set quorum. This
/// wrapper adds only the admin authentication and emits nothing: threshold
/// changes are observable through the returned result and the stored set.
pub fn set_relay_threshold(
    env: &Env,
    caller: &Address,
    threshold: u32,
) -> Result<(), ContractError> {
    let admin = StorageClient::get_admin(env).ok_or(ContractError::NotInitialised)?;
    admin::require_admin(env, caller, &admin)?;
    StorageClient::set_relay_threshold(env, threshold)
}

/// Read the effective relay signer set.
pub fn relay_signer_set(env: &Env) -> RelaySignerSet {
    StorageClient::relay_signer_set(env)
}

/// Read the effective relay approval threshold.
pub fn relay_threshold(env: &Env) -> u32 {
    StorageClient::relay_threshold(env)
}

/// Record a signer's approval of `call_id` and report whether quorum was met.
///
/// The caller must already be authenticated; membership in the effective set
/// is enforced here (`Unauthorized` otherwise). Duplicate approvals never
/// double-count and the approval set is consumed once quorum is met, per
/// ADR-0004.
pub fn approve_relay_call(
    env: &Env,
    call_id: u64,
    caller: &Address,
) -> Result<bool, ContractError> {
    caller.require_auth();
    let signers = StorageClient::get_relay_signers(env);
    admin::require_relay_signer(env, caller, &signers)?;
    StorageClient::approve_relay_call(env, call_id, caller)
}
