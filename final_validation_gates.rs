// Issues #377, #380, #379, #378 - Validation Gates

// ============================================================================
// Issue #377: Treasury balance read failure handling
// ============================================================================

#[derive(Debug, PartialEq, Eq)]
pub enum TreasuryError {
    NotConfigured,
    InsufficientBalance,
    StorageReadFailed,
    InsufficientBalance(i128),
    InvalidAmount,
}

pub fn get_treasury_balance(env: &soroban_sdk::Env) -> Result<i128, TreasuryError> {
    // FIX: Distinguish missing config from zero balance
    env.storage()
        .persistent()
        .get::<_, i128>(&symbol_short!("treas_bal"))
        .ok_or(TreasuryError::NotConfigured)
}

/// Checked balance read that surfaces the specific failure cause instead of
/// collapsing it into a generic error (Issue #557).
pub fn get_treasury_balance_checked(env: &soroban_sdk::Env) -> Result<i128, TreasuryError> {
    let key = symbol_short!("treas_bal");
    let storage = env.storage().persistent();

    if !storage.has(&key) {
        return Err(TreasuryError::NotConfigured);
    }

    storage
        .get::<_, i128>(&key)
        .ok_or(TreasuryError::StorageReadFailed)
}

pub fn withdraw_from_treasury(env: &soroban_sdk::Env, amount: i128) -> Result<(), TreasuryError> {
    // FIX: Reject zero-amount withdrawals before reading balance
    validate_nonzero_amount(amount).map_err(|_| TreasuryError::InvalidAmount)?;

    // FIX: Check config exists first
    let balance = get_treasury_balance(env)?;  // Returns NotConfigured if missing
    // FIX: Propagate the specific balance read error (Issue #557)
    let _balance = get_treasury_balance_checked(env)?;

    // FIX (#520): Use checked accessor and guard against underflow before subtracting
    if amount < 0 || balance < amount {
        return Err(TreasuryError::InsufficientBalance);
    if _balance < amount {
        return Err(TreasuryError::InsufficientBalance(amount));
    }

    let new_balance = balance
        .checked_sub(amount)
        .ok_or(TreasuryError::InsufficientBalance)?;

    env.storage()
        .persistent()
        .set::<_, i128>(&symbol_short!("treas_bal"), &new_balance);

    Ok(())
}

use soroban_sdk::symbol_short;

// ============================================================================
// Issue #380: WASM size gate checks artifact exists
// ============================================================================

/// Cached parsed WASM size limit (Issue #573).
///
/// The limit file is read and parsed at most once per process; the cached
/// value is never persisted across runs, so a fresh process always reflects
/// the current contents of `wasm_size.toml`.
static WASM_SIZE_LIMIT: std::sync::OnceLock<Result<u64, String>> = std::sync::OnceLock::new();

fn load_wasm_size_limit(limit_path: &str) -> Result<u64, String> {
    use std::fs;

    let limit_str = fs::read_to_string(limit_path)
        .map_err(|e| format!("Failed to read limit: {}", e))?;

    limit_str
        .trim()
        .parse()
        .map_err(|e| format!("Invalid limit: {}", e))
}

fn wasm_size_limit(limit_path: &str) -> Result<u64, String> {
    WASM_SIZE_LIMIT
        .get_or_init(|| load_wasm_size_limit(limit_path))
        .clone()
}

pub fn check_wasm_size(wasm_path: &str, limit_path: &str) -> Result<(), String> {
    use std::fs;
    use std::path::Path;

    // FIX: Fail if WASM artifact is missing
    if !Path::new(wasm_path).exists() {
        return Err(format!("WASM artifact not found: {}", wasm_path));
    }

    // Check size against limit
    let metadata = fs::metadata(wasm_path)
        .map_err(|e| format!("Failed to read WASM: {}", e))?;

    let size = metadata.len();

    // Parse limit (cached across checks, Issue #573)
    let limit = wasm_size_limit(limit_path)?;

    if size > limit {
        return Err(format!("WASM size {} exceeds limit {}", size, limit));
    }

    Ok(())
}

// ============================================================================
// Issue #379: Schema migration manifest required
// ============================================================================

pub fn check_schema_migrations(manifest_path: &str) -> Result<(), String> {
    use std::fs;
    use std::path::Path;

    // FIX: Fail if manifest is missing
    if !Path::new(manifest_path).exists() {
        return Err(format!("Migration manifest not found: {}", manifest_path));
    }

    // Parse and validate manifest
    let content = fs::read_to_string(manifest_path)
        .map_err(|e| format!("Failed to read manifest: {}", e))?;

    // Check for migrations (simplified)
    if content.trim().is_empty() {
        return Err("Migration manifest is empty".to_string());
    }

    Ok(())
}

// ============================================================================
// Issue #378: Resource baseline parser rejects malformed input
// ============================================================================

#[derive(Clone)]
pub struct Cost {
    pub name: String,
    pub value: u64,
}

pub struct Baseline {
    pub costs: Vec<Cost>,
}

pub fn parse_baseline(content: &str) -> Result<Baseline, String> {
    let mut costs = Vec::new();

    for (line_no, line) in content.lines().enumerate() {
        let line = line.trim();

        // Skip empty lines
        if line.is_empty() {
            continue;
        }

        // Parse format: "name = value"
        let parts: Vec<&str> = line.split('=').collect();
        if parts.len() != 2 {
            // FIX: Return error instead of silently skipping
            return Err(format!("Line {}: Invalid format: {}", line_no + 1, line));
        }

        let name = parts[0].trim().to_string();
        let value_str = parts[1].trim();

        let value: u64 = value_str.parse()
            .map_err(|_| format!("Line {}: Invalid value: {}", line_no + 1, value_str))?;

        costs.push(Cost { name, value });
    }

    Ok(Baseline { costs })
}

pub fn check_resource_budget(baseline: &Baseline, actual_costs: &[Cost]) -> Result<(), String> {
    for cost in actual_costs {
        if let Some(baseline_cost) = baseline.costs.iter().find(|c| c.name == cost.name) {
            if cost.value > baseline_cost.value {
                return Err(format!("Budget exceeded for {}: {} > {}",
                    cost.name, cost.value, baseline_cost.value));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_malformed_baseline_rejected() {
        let malformed = "name1 = 100\ninvalid line\nname2 = 200";
        assert!(parse_baseline(malformed).is_err());
    }

    #[test]
    fn test_valid_baseline_accepted() {
        let valid = "name1 = 100\nname2 = 200";
        assert!(parse_baseline(valid).is_ok());
    }
}
