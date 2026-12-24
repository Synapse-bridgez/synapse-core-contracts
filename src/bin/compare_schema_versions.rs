//! Off-chain schema-diff tool (`compare-schema-versions`).
//!
//! Prints the additive changes recorded between two schema versions, reading
//! `migrations.toml` next to this crate's manifest. Read-only: it never
//! performs or automates an upgrade (ADR-0005 keeps that decision with
//! operators).
//!
//! Usage:
//! ```text
//! compare-schema-versions <from_version> <to_version>
//! ```
//!
//! The package publishes only a `cdylib`, so this binary is deliberately
//! self-contained (`std` only) instead of linking the contract crate: it re-reads
//! the same `migrations.toml` the on-chain registry and the schema CI gate
//! (`src/schema_ci.rs`) are kept in lockstep with, and an empty range prints
//! "no additive changes recorded" rather than failing, matching the documented
//! contract of `src/migration.rs::compare_schema_versions`.

use std::{env, fs, path::PathBuf, process};

/// One `[[migrations]]` entry of `migrations.toml`.
struct Entry {
    schema_version: u32,
    note: String,
}

fn manifest_path() -> PathBuf {
    if let Ok(path) = env::var("SYNAPSE_SCHEMA_CHECK_MANIFEST") {
        return PathBuf::from(path);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations.toml")
}

/// Minimal TOML subset parser: `schema_version = <n>` and `note = "…"`.
fn parse_entries(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut current: Option<(u32, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("[[migrations]]") {
            if let Some((schema_version, note)) = current.take() {
                entries.push(Entry { schema_version, note });
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("schema_version") {
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                let digits: String = value
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(parsed) = digits.parse::<u32>() {
                    if let Some(entry) = current.as_mut() {
                        entry.0 = parsed;
                    } else {
                        current = Some((parsed, String::new()));
                    }
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("note") {
            if let Some(value) = rest.trim_start().strip_prefix('=') {
                let note = value
                    .trim()
                    .trim_start_matches("\"\"\"")
                    .trim_start_matches('"')
                    .trim_end_matches("\"\"\"")
                    .trim_end_matches('"')
                    .to_string();
                if let Some(entry) = current.as_mut() {
                    entry.1 = note;
                }
            }
        }
    }
    if let Some((schema_version, note)) = current.take() {
        entries.push(Entry { schema_version, note });
    }
    entries
}

fn main() {
    let mut args = env::args().skip(1);
    let from = args
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(0);
    let to = args
        .next()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(1);

    let path = manifest_path();
    let text = fs::read_to_string(&path).unwrap_or_else(|error| {
        eprintln!("cannot read {}: {error}", path.display());
        process::exit(2);
    });

    let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
    let mut matched = Vec::new();
    for entry in parse_entries(&text) {
        if entry.schema_version > lo && entry.schema_version <= hi {
            matched.push(entry);
        }
    }

    println!("schema diff {lo} -> {hi}");
    if matched.is_empty() {
        println!("no additive changes recorded");
        return;
    }
    for entry in matched {
        println!("v{} {}", entry.schema_version, entry.note.replace('\\', ""));
    }
}
