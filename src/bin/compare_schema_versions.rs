//! Off-chain tool: compare schema versions between contract deployments.
//!
//! Reads the SCHEMA_VERSION constant baked into this binary at compile time
//! and prints it. Operators can diff two deployments by running this binary
//! against each WASM or by calling the on-chain `schema_version()` query and
//! comparing the returned value with the constant below.
//!
//! # Usage
//!
//! ```bash
//! cargo run --bin compare-schema-versions
//! ```
//!
//! # Exit codes
//!
//! * `0` — schema version printed successfully.
//!
//! See `DEPLOYMENT.md` for the full pre-upgrade planning checklist.

/// Compile-time schema version, kept in sync with `src/types.rs`.
///
/// Bump this constant alongside [`types::SCHEMA_VERSION`] on any storage
/// layout change. The contract's on-chain `schema_version()` query returns
/// the same value at runtime; diffing the two tells operators whether a
/// new WASM deployment changes the storage layout.
const SCHEMA_VERSION: u32 = 1;

fn main() {
    println!("synapse-core-contract schema version: {SCHEMA_VERSION}");
}
