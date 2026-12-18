use crate::types::ContractError;

/// Every `ContractError` variant's numeric code, as a `(code, variant_name)` pair.
///
/// This list is the single source of truth used by the doc-sync test below.
/// When a new variant is added to `ContractError`, add it here as well; the
/// test will then fail until `docs/error-codes.md` documents the new code.
fn contract_error_codes() -> Vec<(u32, &'static str)> {
    vec![
        (1, "Unauthorized"),
        (2, "InvalidInput"),
        (3, "NotFound"),
        (4, "AlreadyExists"),
        (5, "InsufficientFunds"),
        (6, "InvalidState"),
        (7, "Overflow"),
        (8, "Underflow"),
        (9, "NotInitialized"),
        (10, "AlreadyInitialized"),
        (11, "Paused"),
        (12, "NotPaused"),
        (13, "InvalidSignature"),
        (14, "Expired"),
        (15, "NotExpired"),
        (16, "InvalidAmount"),
        (17, "InvalidAddress"),
        (18, "InvalidToken"),
        (19, "InvalidContract"),
        (20, "InvalidVersion"),
        (21, "UnsupportedOperation"),
        (22, "RateLimited"),
        (23, "Timeout"),
        (24, "Cancelled"),
        (25, "Unknown"),
    ]
}

/// Extract the set of numeric error codes documented in `docs/error-codes.md`.
///
/// The doc table is expected to contain rows whose first cell is a numeric
/// code, e.g. `| 1 | Unauthorized | ... |`.
fn documented_error_codes() -> Vec<u32> {
    let doc = include_str!("../docs/error-codes.md");
    let mut codes = Vec::new();

    for line in doc.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            continue;
        }

        let mut cells = trimmed.split('|').map(str::trim);
        // Skip the leading empty cell produced by the leading '|'.
        let _ = cells.next();
        let Some(first_cell) = cells.next() else {
            continue;
        };

        if let Ok(code) = first_cell.parse::<u32>() {
            codes.push(code);
        }
    }

    codes
}

#[test]
fn contract_error_codes_match_docs() {
    let variant_codes: Vec<u32> = contract_error_codes().into_iter().map(|(c, _)| c).collect();
    let doc_codes = documented_error_codes();

    // Every ContractError variant must be documented.
    for (code, name) in contract_error_codes() {
        assert!(
            doc_codes.contains(&code),
            "ContractError::{name} (code {code}) is missing from docs/error-codes.md"
        );
    }

    // Every documented code must correspond to an existing ContractError variant.
    for code in &doc_codes {
        assert!(
            variant_codes.contains(code),
            "docs/error-codes.md documents code {code}, which is not a ContractError variant"
        );
    }

    // Guard against duplicate codes in the doc table.
    let mut sorted = doc_codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        doc_codes.len(),
        "docs/error-codes.md contains duplicate error codes"
    );
}

#[test]
fn contract_error_codes_are_unique() {
    let mut codes: Vec<u32> = contract_error_codes().into_iter().map(|(c, _)| c).collect();
    let original_len = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), original_len, "ContractError codes must be unique");
}

#[test]
fn contract_error_codes_are_contiguous_from_one() {
    let mut codes: Vec<u32> = contract_error_codes().into_iter().map(|(c, _)| c).collect();
    codes.sort_unstable();
    for (idx, code) in codes.iter().enumerate() {
        assert_eq!(
            *code,
            (idx as u32) + 1,
            "ContractError codes must be contiguous starting at 1"
        );
    }
}

#[test]
fn contract_error_variants_are_covered() {
    // Compile-time-ish guard: ensure the helper list references real variants.
    // If a variant is renamed or removed, this match will fail to compile.
    let _ = |e: ContractError| match e {
        ContractError::Unauthorized => 1,
        ContractError::InvalidInput => 2,
        ContractError::NotFound => 3,
        ContractError::AlreadyExists => 4,
        ContractError::InsufficientFunds => 5,
        ContractError::InvalidState => 6,
        ContractError::Overflow => 7,
        ContractError::Underflow => 8,
        ContractError::NotInitialized => 9,
        ContractError::AlreadyInitialized => 10,
        ContractError::Paused => 11,
        ContractError::NotPaused => 12,
        ContractError::InvalidSignature => 13,
        ContractError::Expired => 14,
        ContractError::NotExpired => 15,
        ContractError::InvalidAmount => 16,
        ContractError::InvalidAddress => 17,
        ContractError::InvalidToken => 18,
        ContractError::InvalidContract => 19,
        ContractError::InvalidVersion => 20,
        ContractError::UnsupportedOperation => 21,
        ContractError::RateLimited => 22,
        ContractError::Timeout => 23,
        ContractError::Cancelled => 24,
        ContractError::Unknown => 25,
    };
}
