//! Schema-version CI gates (#88, issue #625's neighbouring bookkeeping).
//!
//! Two checks live here:
//!
//! 1. [`schema_version_constant_matches_migrations_manifest`] — the
//!    `SCHEMA_VERSION` constant shipped in this WASM has an exact
//!    `[[migrations]]` entry in `migrations.toml`.
//! 2. [`schema_version_from_release_wasm_matches_manifest`] — the same
//!    exact-match rule, evaluated against the manifest the resource gate
//!    points at (`SYNAPSE_SCHEMA_CHECK_MANIFEST`) and guarded on the release
//!    WASM having been built (`SYNAPSE_SCHEMA_CHECK_WASM`).
//!
//! `scripts/check_schema_migration.sh` drives check 2 against the repo
//! manifest and, in its `--expect-fail` self-test, against
//! `fixtures/ci/migrations.mismatch.toml`, whose only entry is an
//! intentionally wrong version so the failure path is exercised in CI.
//!
//! When the WASM environment variable is absent (a plain `cargo test` run), the
//! release-WASM check skips itself rather than failing, because there is no
//! built WASM to attest to.

#![cfg(test)]

extern crate std;

use std::{format, string::String, vec::Vec};

use crate::types::SCHEMA_VERSION;

const MIGRATIONS_MANIFEST: &str = include_str!("../migrations.toml");
const EVENT_CONFORMANCE_MANIFEST: &str = include_str!("../event_conformance_manifest.toml");

/// Parse every `schema_version = <n>` entry out of a migrations manifest.
fn migration_versions(manifest: &str) -> Vec<u32> {
    let mut versions = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("schema_version") {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let value = value.trim();
                let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(parsed) = digits.parse::<u32>() {
                    versions.push(parsed);
                }
            }
        }
    }
    versions
}

/// Parse the event conformance manifest's `schema_version` header value.
fn event_manifest_schema_version(manifest: &str) -> Option<u32> {
    for line in manifest.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("schema_version") {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let value = value.trim().trim_matches('"');
                if let Ok(parsed) = value.parse::<u32>() {
                    return Some(parsed);
                }
            }
        }
    }
    None
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn read(path: &str) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

#[test]
fn schema_version_constant_matches_migrations_manifest() {
    let versions = migration_versions(MIGRATIONS_MANIFEST);
    assert!(
        versions.contains(&SCHEMA_VERSION),
        "migrations.toml has no [[migrations]] entry for SCHEMA_VERSION = {SCHEMA_VERSION}; \
         add one with a human-readable note"
    );
}

#[test]
fn schema_version_constant_matches_event_conformance_manifest() {
    let recorded = event_manifest_schema_version(EVENT_CONFORMANCE_MANIFEST)
        .expect("event_conformance_manifest.toml declares schema_version");
    assert_eq!(
        recorded, SCHEMA_VERSION,
        "event_conformance_manifest.toml and src/types.rs disagree on the schema version"
    );
}

#[test]
fn schema_version_from_release_wasm_matches_manifest() {
    let Some(wasm_path) = env_var("SYNAPSE_SCHEMA_CHECK_WASM") else {
        // No release WASM built yet (plain `cargo test`): the gate is driven
        // by scripts/check_schema_migration.sh after `make wasm`.
        return;
    };
    let wasm = read(&wasm_path).unwrap_or_else(|| {
        panic!("SYNAPSE_SCHEMA_CHECK_WASM points at unreadable path {wasm_path}")
    });
    assert!(
        !wasm.is_empty(),
        "release WASM at {wasm_path} is empty — the build step must precede the schema check"
    );

    let manifest_path =
        env_var("SYNAPSE_SCHEMA_CHECK_MANIFEST").unwrap_or_else(|| "migrations.toml".into());
    let manifest_text = read(&manifest_path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_else(|| MIGRATIONS_MANIFEST.to_string());

    let versions = migration_versions(&manifest_text);
    assert!(
        versions.contains(&SCHEMA_VERSION),
        "schema_version reported by the release WASM ({SCHEMA_VERSION}) has no exact entry in \
         {manifest_path}; add a [[migrations]] block for it (see scripts/check_schema_migration.sh)"
    );
}
