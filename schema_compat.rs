// src/migration.rs - Issue #373 / #616
// Schema diff treats added required field as compatible

use soroban_sdk::Symbol;

#[derive(Debug, Clone, PartialEq)]
pub enum SchemaChange {
    FieldAdded { name: String },
    FieldRemoved { name: String },
    FieldTypeChanged { name: String },
}

/// Classify whether a single schema change is backward-compatible.
///
/// An added field is only compatible when it carries a default value (i.e. it
/// is optional): existing records that do not include the field can still be
/// read without error.  An added field with no default is *breaking* because
/// any reader that expects the new schema will fail on a record written by the
/// old schema.
///
/// A removed field is always breaking; existing records carry the field and
/// readers compiled against the new schema will not know how to handle it.
///
/// A type change is always breaking.
pub fn is_change_compatible(change: &SchemaChange, field: &SchemaField) -> bool {
    match change {
        SchemaChange::FieldAdded { .. } => field.is_optional,  // only compatible if optional
        SchemaChange::FieldRemoved { .. } => false,  // INCOMPATIBLE
        SchemaChange::FieldTypeChanged { .. } => false,  // Incompatible
    }
}

#[derive(Debug, Clone)]
pub struct SchemaField {
    pub name: String,
    pub field_type: String,
    /// Whether the field has a default value and may be absent in older
    /// records.  An added field that is not optional is breaking because
    /// existing records lack the field.
    pub is_optional: bool,
}

#[derive(Debug, Clone)]
pub struct Schema {
    pub version: u32,
    pub fields: Vec<SchemaField>,
}

pub fn compare_schema_versions(old: &Schema, new: &Schema) -> Result<Vec<SchemaChange>, String> {
    let mut changes = Vec::new();

    // Detect removed fields (always incompatible)
    for old_field in &old.fields {
        if !new.fields.iter().any(|f| f.name == old_field.name) {
            let removal = SchemaChange::FieldRemoved {
                name: old_field.name.clone(),
            };

            if !is_change_compatible(&removal, old_field) {
                return Err(format!("Incompatible change: field '{}' removed", old_field.name));
            }

            changes.push(removal);
        }
    }

    // Detect added fields — compatible only when the field is optional
    for new_field in &new.fields {
        if !old.fields.iter().any(|f| f.name == new_field.name) {
            let addition = SchemaChange::FieldAdded {
                name: new_field.name.clone(),
            };

            if !is_change_compatible(&addition, new_field) {
                return Err(format!(
                    "Incompatible change: required field '{}' added (no default)",
                    new_field.name
                ));
            }

            changes.push(addition);
        }
    }

    // Detect type changes (always incompatible)
    for old_field in &old.fields {
        if let Some(new_field) = new.fields.iter().find(|f| f.name == old_field.name) {
            if old_field.field_type != new_field.field_type {
                return Err(format!(
                    "Incompatible change: field '{}' type changed from {} to {}",
                    old_field.name, old_field.field_type, new_field.field_type
                ));
            }
        }
    }

    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_removed_field_is_incompatible() {
        let old = Schema {
            version: 1,
            fields: vec![SchemaField {
                name: "field1".into(),
                field_type: "u32".into(),
                is_optional: false,
            }],
        };

        let new = Schema {
            version: 2,
            fields: vec![],  // Field removed
        };

        let result = compare_schema_versions(&old, &new);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("Incompatible"));
    }

    #[test]
    fn test_added_optional_field_is_compatible() {
        let old = Schema {
            version: 1,
            fields: vec![],
        };

        let new = Schema {
            version: 2,
            fields: vec![SchemaField {
                name: "new_field".into(),
                field_type: "u32".into(),
                is_optional: true,
            }],
        };

        let result = compare_schema_versions(&old, &new);
        assert!(result.is_ok());
    }

    #[test]
    fn test_added_required_field_is_incompatible() {
        let old = Schema {
            version: 1,
            fields: vec![],
        };

        let new = Schema {
            version: 2,
            fields: vec![SchemaField {
                name: "required_field".into(),
                field_type: "u32".into(),
                is_optional: false,  // no default — breaking
            }],
        };

        let result = compare_schema_versions(&old, &new);
        assert!(result.is_err(), "adding a required field must be breaking");
        assert!(result.unwrap_err().contains("Incompatible"));
    }
}
