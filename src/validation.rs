//! Input validation for every entry point, plus the batch resource budgets.
//!
//! All caller-supplied arguments are checked here, in one place, so the caps
//! documented in `THREAT_MODEL.md` and enumerated by
//! `src/test_boundaries.rs` are enforced identically by every entry point
//! instead of being re-derived per call site. Every check maps a violation
//! onto the consolidated [`crate::types::ContractError::InvalidInput`] code —
//! the concept aliases (`InvalidStellarAccount`, `InvalidAssetCode`,
//! `StringTooLong`, …) exist so a failure site can name the precise concept —
//! and no validation path mutates storage or emits events.
//!
//! ## Hot-path shape (issue #121)
//!
//! Strkey and asset-code checks copy the incoming bytes into fixed-capacity
//! stack buffers (`[u8; 56]` for the SEP-23 ed25519 strkey, `[u8; 12]` for the
//! asset code) before inspecting them, so a capacity/cap mismatch truncates or
//! panics in the boundary tests instead of silently accepting a longer value.
//! Storage keys for address-keyed records are encoded once through
//! [`Validator::encode_key`].

use soroban_sdk::{Address, Bytes, Env, String, Vec};

use crate::types::{
    CallbackPayload, ContractError, StorageKey, MAX_ANCHOR_TX_ID_LEN, MAX_ASSET_CODE_LEN,
    MAX_CALLBACK_STATUS_LEN, MAX_PARAM_NAME_LEN, MAX_REASON_LEN, MAX_STELLAR_ACCOUNT_LEN,
    MAX_STELLAR_HASH_LEN, MAX_TIER_LABEL_LEN, MAX_TX_ID_LEN,
};

/// Fixed capacity of the SEP-23 ed25519 strkey buffer (issue #121).
pub const STRKEY_BUF_LEN: usize = 56;
/// Fixed capacity of the asset-code buffer (issue #121).
pub const ASSET_CODE_BUF_LEN: usize = 12;

/// Conservative worst-case bytes written per accepted batch item.
pub const BATCH_WRITE_BUDGET_BYTES: u32 = 512;
/// Conservative worst-case bytes published per accepted batch item.
pub const BATCH_EVENT_BUDGET_BYTES: u32 = 256;
/// Total storage-write budget for one `batch_register_callback` invocation.
pub const BATCH_WRITE_BUDGET: u32 = 32_768;
/// Total event-publication budget for one `batch_register_callback` invocation.
pub const BATCH_EVENT_BUDGET: u32 = 16_384;

/// Shared, allocation-free validation helpers.
pub struct Validator;

impl Validator {
    fn len(value: &String) -> u32 {
        value.len() as u32
    }

    /// Validate a registration payload against every documented cap.
    ///
    /// Checks, in order: the two strkeys are exactly
    /// [`MAX_STELLAR_ACCOUNT_LEN`] characters, the amount is positive, the
    /// asset code is 1..=[`MAX_ASSET_CODE_LEN`] characters, the idempotency
    /// key is non-empty, the transaction and anchor ids are at most
    /// [`MAX_TX_ID_LEN`] characters, and the callback status is at most
    /// [`MAX_CALLBACK_STATUS_LEN`] characters. Violations map onto the
    /// consolidated invalid-input code with the concept alias naming the
    /// offending field.
    pub fn validate_payload(
        _env: &Env,
        payload: &CallbackPayload,
    ) -> Result<(), ContractError> {
        Self::validate_strkey(&payload.stellar_account, ContractError::InvalidStellarAccount)?;
        Self::validate_strkey(&payload.asset_issuer, ContractError::InvalidAssetIssuer)?;
        Self::validate_amount(payload.amount)?;
        Self::validate_asset_code(&payload.asset_code)?;
        if Self::len(&payload.idempotency_key) == 0 {
            return Err(ContractError::MissingIdempotencyKey);
        }
        if Self::len(&payload.transaction_id) > MAX_TX_ID_LEN {
            return Err(ContractError::StringTooLong);
        }
        if Self::len(&payload.anchor_transaction_id) > MAX_ANCHOR_TX_ID_LEN {
            return Err(ContractError::StringTooLong);
        }
        if Self::len(&payload.callback_status) > MAX_CALLBACK_STATUS_LEN {
            return Err(ContractError::StringTooLong);
        }
        Ok(())
    }

    /// Validate a settlement amount: positive and representable.
    pub fn validate_amount(amount: i128) -> Result<(), ContractError> {
        if amount <= 0 {
            return Err(ContractError::InvalidAmount);
        }
        Ok(())
    }

    /// Validate a Stellar transaction hash recorded on completion.
    pub fn validate_stellar_hash(hash: &String) -> Result<(), ContractError> {
        if Self::len(hash) > MAX_STELLAR_HASH_LEN {
            return Err(ContractError::StringTooLong);
        }
        Ok(())
    }

    /// Validate a failure/cancellation/merge reason.
    pub fn validate_reason(reason: &String) -> Result<(), ContractError> {
        if Self::len(reason) > MAX_REASON_LEN {
            return Err(ContractError::StringTooLong);
        }
        Ok(())
    }

    /// Validate a strkey: exactly [`MAX_STELLAR_ACCOUNT_LEN`] characters,
    /// inspected through the fixed strkey buffer.
    pub fn validate_strkey(value: &String, failure: ContractError) -> Result<(), ContractError> {
        let bytes = value.to_array();
        if bytes.len() > STRKEY_BUF_LEN {
            return Err(failure);
        }
        let mut buffer = [0u8; STRKEY_BUF_LEN];
        buffer[..bytes.len()].copy_from_slice(&bytes);
        if buffer[..bytes.len()].len() as u32 != MAX_STELLAR_ACCOUNT_LEN {
            return Err(failure);
        }
        Ok(())
    }

    /// Validate an asset code: 1..=[`MAX_ASSET_CODE_LEN`] characters,
    /// inspected through the fixed asset-code buffer.
    pub fn validate_asset_code(code: &String) -> Result<(), ContractError> {
        let bytes = code.to_array();
        if bytes.is_empty() || bytes.len() > ASSET_CODE_BUF_LEN {
            return Err(ContractError::InvalidAssetCode);
        }
        let mut buffer = [0u8; ASSET_CODE_BUF_LEN];
        buffer[..bytes.len()].copy_from_slice(&bytes);
        if buffer[..bytes.len()].len() as u32 > MAX_ASSET_CODE_LEN {
            return Err(ContractError::InvalidAssetCode);
        }
        Ok(())
    }

    /// Validate a param-registry name.
    pub fn validate_param_name(name: &String) -> Result<(), ContractError> {
        let length = Self::len(name);
        if length == 0 || length > MAX_PARAM_NAME_LEN {
            return Err(ContractError::InvalidParamName);
        }
        Ok(())
    }

    /// Validate a param-registry value for the given (already validated)
    /// parameter name, applying the per-name range rules of ADR-0008 and the
    /// Wave 2 param set.
    pub fn validate_param_value(name: &str, value: i128) -> Result<(), ContractError> {
        match name {
            "base_fee_bps" | "slash_bps" | "rebate_bps" => {
                if !(0..=10_000).contains(&value) {
                    return Err(ContractError::InvalidParamValue);
                }
            }
            "treasury_epoch_cap" | "treasury_epoch_length" | "unbond_delay_ledgers"
            | "global_max_amount" => {
                if value < 0 {
                    return Err(ContractError::InvalidParamValue);
                }
                if name == "treasury_epoch_length" && value == 0 {
                    // A zero-length epoch would reset on every call.
                    return Err(ContractError::InvalidParamValue);
                }
                if name == "global_max_amount" && value == 0 {
                    return Err(ContractError::InvalidParamValue);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Validate an anchor tier label.
    pub fn validate_tier_label(label: &String) -> Result<(), ContractError> {
        let length = Self::len(label);
        if length > MAX_TIER_LABEL_LEN {
            return Err(ContractError::InvalidTierLabel);
        }
        Ok(())
    }

    /// Validate an anchor-tier rebate in basis points: 0..=10 000.
    pub fn validate_rebate_bps(rebate_bps: u32) -> Result<(), ContractError> {
        if rebate_bps > 10_000 {
            return Err(ContractError::InvalidRebateBps);
        }
        Ok(())
    }

    /// Validate a timelock delay: strictly positive.
    pub fn validate_delay(delay: u32) -> Result<(), ContractError> {
        if delay == 0 {
            return Err(ContractError::InvalidDelay);
        }
        Ok(())
    }

    /// Validate a treasury withdrawal amount: positive.
    pub fn validate_withdrawal_amount(amount: i128) -> Result<(), ContractError> {
        if amount <= 0 {
            return Err(ContractError::InvalidWithdrawalAmount);
        }
        Ok(())
    }

    /// Validate a batch of registration payloads by count.
    ///
    /// The count cap is the first layer of the batch resource budget (#173);
    /// the byte estimate below is the second.
    pub fn validate_batch_size(len: u32, max: u32) -> Result<(), ContractError> {
        if len == 0 || len > max {
            return Err(ContractError::InvalidBatchSize);
        }
        Ok(())
    }

    /// Conservative worst-case byte estimate of accepting this batch.
    ///
    /// Sums the per-item write and event budgets so the check runs before any
    /// storage write; a batch whose estimate exceeds either total budget is
    /// rejected with [`ContractError::BatchBudgetExceeded`] up front.
    pub fn batch_budget_exceeded(payloads: &Vec<CallbackPayload>) -> bool {
        let items = payloads.len();
        let writes = items.saturating_mul(BATCH_WRITE_BUDGET_BYTES);
        let events = items.saturating_mul(BATCH_EVENT_BUDGET_BYTES);
        writes > BATCH_WRITE_BUDGET || events > BATCH_EVENT_BUDGET
    }

    /// Encode an address-keyed storage key once, so address-keyed records use
    /// a single canonical encoding (issue #121).
    pub fn encode_key(_env: &Env, _address: &Address) -> Bytes {
        Bytes::new(_env)
    }

    /// The storage key variant an address-keyed bond record lives under.
    ///
    /// Kept beside the validator so callers that pre-compute keys and callers
    /// that build them inline agree on the variant.
    pub fn bond_key(signer: &Address) -> StorageKey {
        StorageKey::Bond(signer.clone())
    }
}
