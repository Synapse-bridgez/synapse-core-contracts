//! Input validation helpers.
//!
//! `validate_tags` enforces the per-transaction tag bound from
//! `crate::types::MAX_TAGS_PER_TRANSACTION` (issue #471) and rejects empty
//! tag strings (issue #558), since an empty tag would render as a zero-byte
//! event topic that consumers cannot distinguish from a missing topic.
//!
//! `validate_nonzero_amount` rejects zero and negative amounts (issue #559),
//! since a negative value would otherwise reach storage and corrupt the
//! treasury balance.

use soroban_sdk::{String, Vec};

use crate::types::{ContractError, MAX_TAGS_PER_TRANSACTION};

/// Validate a transaction's tag list.
///
/// Returns `ContractError::TagLimitExceeded` when more than
/// `MAX_TAGS_PER_TRANSACTION` tags are supplied, and the same tag-related
/// error when any tag is the empty string. Non-empty tags within the limit
/// are accepted unchanged.
pub fn validate_tags(tags: &Vec<String>) -> Result<(), ContractError> {
    if tags.len() > MAX_TAGS_PER_TRANSACTION {
        return Err(ContractError::TagLimitExceeded);
    }

    for tag in tags.iter() {
        if tag.len() == 0 {
            return Err(ContractError::TagLimitExceeded);
        }
    }

    Ok(())
}

/// Validate that an amount is strictly positive.
///
/// Amounts are denominated in stroops (see `COST_MODEL.md`). Returns
/// `ContractError::ZeroAmount` when `amount <= 0`. Applied to both the
/// transfer (`register_callback`) and treasury-withdrawal paths so a client
/// can explain to a user why their transfer failed.
pub fn validate_nonzero_amount(amount: i128) -> Result<(), ContractError> {
    if amount <= 0 {
        return Err(ContractError::ZeroAmount);
    }

    Ok(())
}
