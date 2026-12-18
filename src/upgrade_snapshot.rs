use crate::types::ContractError;

/// Captures an upgrade snapshot by comparing the current schema against the
/// previous schema version. Returns an error if the schema comparison fails,
/// ensuring no snapshot is written for an invalid comparison.
pub fn capture(
    current_schema: &str,
    previous_schema: &str,
) -> Result<UpgradeSnapshot, ContractError> {
    let diff = compare_schema_versions(current_schema, previous_schema)?;

    let snapshot = UpgradeSnapshot {
        schema_diff: diff,
        captured_at: current_timestamp(),
    };

    Ok(snapshot)
}

fn compare_schema_versions(
    current_schema: &str,
    previous_schema: &str,
) -> Result<SchemaDiff, ContractError> {
    if current_schema.is_empty() || previous_schema.is_empty() {
        return Err(ContractError::InvalidSchema);
    }

    Ok(SchemaDiff {
        current: current_schema.to_string(),
        previous: previous_schema.to_string(),
    })
}

fn current_timestamp() -> u64 {
    0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeSnapshot {
    pub schema_diff: SchemaDiff,
    pub captured_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaDiff {
    pub current: String,
    pub previous: String,
}
