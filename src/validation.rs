use soroban_sdk::{String, Vec};

use crate::types::{ContractError, Transaction, MAX_TAGS_PER_TRANSACTION};

/// Validates the tags attached to a transaction.
///
/// Returns `ContractError::TooManyTags` when the tag count exceeds
/// `MAX_TAGS_PER_TRANSACTION`, and `ContractError::InvalidTag(tag)` when a tag
/// is empty or otherwise invalid, carrying the offending tag value.
pub fn validate_tags(tx: &Transaction) -> Result<(), ContractError> {
    if tx.tags.len() > MAX_TAGS_PER_TRANSACTION {
        return Err(ContractError::TooManyTags);
    }

    for tag in tx.tags.iter() {
        if tag.len() == 0 {
            return Err(ContractError::InvalidTag(tag));
        }
    }

    Ok(())
}
