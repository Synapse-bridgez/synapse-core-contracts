//! # Shared test rendering helpers
//!
//! Deterministic, human-diffable text renderings of the contract's
//! *observable* behaviour — emitted events and persisted ledger state — used
//! by:
//!
//! * [`crate::test_event_snapshots`] (#133) to pin exact event payloads
//!   against committed fixtures, and
//! * [`crate::test_profile_diff`] (#131) to compare the same scenario across
//!   the `release` and `release-with-logs` build profiles.
//!
//! Every rendering carries two views of the same value: a readable form (for
//! reviewing diffs) and the raw XDR bytes as hex (so a byte-level change that
//! the readable form happens to hide still fails the comparison).
//!
//! Nothing here may depend on the build profile (e.g. `cfg!(debug_assertions)`)
//! or on host-side randomness: the renderings must be byte-identical for
//! identical contract behaviour.

#![cfg(test)]

extern crate std;

use std::{format, string::String, vec::Vec};

use soroban_sdk::{
    testutils::Events,
    xdr::{Limits, ScVal, WriteXdr},
    Env, TryFromVal, Val,
};

/// Render a single [`ScVal`] in a compact, stable, readable form.
///
/// Struct payloads (`#[contracttype]` structs encode as `ScVal::Map` with
/// symbol keys) render as `{field: value, …}` in wire order; unit enum
/// variants (`ScVal::Vec([Symbol])`) render as `[Variant]`.
///
/// Variants this helper does not recognise render as a deterministic
/// `<unknown:VariantName>` placeholder rather than panicking, so a snapshot
/// mismatch still produces a readable diff instead of aborting the harness.
pub fn render_scval(v: &ScVal) -> String {
    match v {
        ScVal::Bool(b) => Ok(format!("{b}")),
        ScVal::Void => Ok("void".into()),
        ScVal::U32(n) => Ok(format!("u32:{n}")),
        ScVal::I32(n) => Ok(format!("i32:{n}")),
        ScVal::U64(n) => Ok(format!("u64:{n}")),
        ScVal::I64(n) => Ok(format!("i64:{n}")),
        ScVal::I128(parts) => {
            let n = ((parts.hi as i128) << 64) | parts.lo as i128;
            Ok(format!("i128:{n}"))
        }
        ScVal::U128(parts) => {
            let n = ((parts.hi as u128) << 64) | parts.lo as u128;
            Ok(format!("u128:{n}"))
        }
        ScVal::Symbol(s) => Ok(format!("sym:{}", s.0)),
        ScVal::String(s) => Ok(format!("str:{:?}", std::string::String::from_utf8_lossy(&s.0))),
        ScVal::Bytes(b) => Ok(format!("bytes:{}", hex(b.as_slice()))),
        ScVal::Address(a) => Ok(format!("addr:{a}")),
        ScVal::Vec(Some(items)) => {
            let inner: Result<Vec<String>, String> = items.iter().map(render_scval).collect();
            Ok(format!("[{}]", inner?.join(", ")))
        }
        ScVal::Map(Some(entries)) => {
            let inner: Result<Vec<String>, String> = entries
                .iter()
                .map(|e| {
                    Ok(format!(
                        "{}: {}",
                        render_map_key(&e.key)?,
                        render_scval(&e.val)?
                    ))
                })
                .collect();
            Ok(format!("{{{}}}", inner?.join(", ")))
        }
        // Anything the contract does not currently emit falls back to a
        // deterministic placeholder naming the variant — never a panic, so
        // snapshot assertions still surface a diff.
        other => format!("<unknown:{}>", scval_variant_name(other)),
    }
}

/// Stable, human-readable name for an [`ScVal`] variant, used to build the
/// placeholder for variants [`render_scval`] does not handle explicitly.
fn scval_variant_name(v: &ScVal) -> &'static str {
    match v {
        ScVal::Bool(_) => "Bool",
        ScVal::Void => "Void",
        ScVal::Error(_) => "Error",
        ScVal::U32(_) => "U32",
        ScVal::I32(_) => "I32",
        ScVal::U64(_) => "U64",
        ScVal::I64(_) => "I64",
        ScVal::Timepoint(_) => "Timepoint",
        ScVal::Duration(_) => "Duration",
        ScVal::U128(_) => "U128",
        ScVal::I128(_) => "I128",
        ScVal::U256(_) => "U256",
        ScVal::I256(_) => "I256",
        ScVal::Bytes(_) => "Bytes",
        ScVal::String(_) => "String",
        ScVal::Symbol(_) => "Symbol",
        ScVal::Vec(_) => "Vec",
        ScVal::Map(_) => "Map",
        ScVal::Address(_) => "Address",
        ScVal::LedgerKeyContractInstance => "LedgerKeyContractInstance",
        ScVal::LedgerKeyNonce(_) => "LedgerKeyNonce",
        ScVal::ContractInstance(_) => "ContractInstance",
    }
}

fn render_map_key(k: &ScVal) -> Result<String, String> {
    match k {
        ScVal::Symbol(s) => Ok(format!("{}", s.0)),
        other => render_scval(other),
    }
}

/// Lower-case hex encoding.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// XDR-encode a value and hex it.
pub fn xdr_hex<T: WriteXdr>(v: &T) -> String {
    hex(&v
        .to_xdr(Limits::none())
        .expect("XDR encoding cannot fail for host values"))
}

fn to_scval(env: &Env, v: &Val) -> ScVal {
    ScVal::try_from_val(env, v).expect("every emitted Val converts to ScVal")
}

/// Render every contract event published by the **most recent** top-level
/// invocation, in emission order.
///
/// Each event produces three lines:
///
/// ```text
/// topics: [sym:synapse, sym:reg]
/// data:   {tx_id: str:"tx-1", …}
/// xdr:    <hex(topics ScVal::Vec)>|<hex(data ScVal)>
/// ```
///
/// The emitting contract id is intentionally omitted: it is an artefact of
/// test registration order, not of the payload shape subscribers depend on.
pub fn render_last_events(env: &Env) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (_contract, topics, data) in env.events().all().iter() {
        let topic_vals: Vec<ScVal> = topics.iter().map(|t| to_scval(env, &t)).collect();
        let topics_sc = ScVal::Vec(Some(
            topic_vals
                .clone()
                .try_into()
                .expect("topic count fits ScVec"),
        ));
        let data_sc = to_scval(env, &data);
        let rendered_topics: Result<Vec<String>, String> =
            topic_vals.iter().map(render_scval).collect();
        out.push(format!("topics: [{}]", rendered_topics?.join(", ")));
        out.push(format!("data:   {}", render_scval(&data_sc)?));
        out.push(format!(
            "xdr:    {}|{}",
            xdr_hex(&topics_sc),
            xdr_hex(&data_sc)
        ));
    }
    Ok(out)
}

/// Render every ledger entry currently in the test host's storage, sorted by
/// the XDR encoding of its key so the order is independent of host map
/// iteration order.
///
/// Each entry renders as `key-xdr => entry-xdr ttl=<live_until>`: exact bytes,
/// so any divergence in stored state — including a field that no event or
/// return value exposes — shows up in a comparison.
pub fn render_ledger_state(env: &Env) -> Vec<String> {
    let snapshot = env.to_ledger_snapshot();
    // Index the snapshot's keys once so each entry can be looked up directly
    // instead of re-walking the full key set per row.
    let mut index: Vec<(Vec<u8>, &(soroban_sdk::xdr::LedgerEntry, Option<u32>))> = snapshot
        .ledger_entries
        .iter()
        .map(|(key, value)| (key.as_ref().to_vec(), value))
        .collect();
    index.sort_by(|a, b| a.0.cmp(&b.0));
    let mut rows: Vec<String> = Vec::with_capacity(index.len());
    for (key_bytes, (entry, live_until)) in index {
        let ttl = match live_until {
            Some(l) => format!("{l}"),
            None => "none".into(),
        };
        rows.push(format!(
            "{} => {} ttl={}",
            hex(&key_bytes),
            xdr_hex(&entry.data),
            ttl
        ));
    }
    rows
}

/// Render every contract event from the most recent invocation in a
/// human-readable, one-field-per-line format.
///
/// Each event is prefixed with a numbered heading and each field is indented:
///
/// ```text
/// --- event 1 ---
///   topics: [sym:synapse, sym:reg]
///   data:   {tx_id: str:"tx-1", …}
///   xdr:    <hex>|<hex>
/// --- event 2 ---
///   ...
/// ```
///
/// Built from [`render_last_events`], which returns groups of 3 lines per
/// event. Use this in assertion messages so screen readers see one field per
/// line instead of a dense single-line blob.
pub fn render_last_events_readable(env: &Env) -> String {
    let lines = render_last_events(env);
    let mut out = String::new();
    for (i, chunk) in lines.chunks(3).enumerate() {
        out.push_str(&format!("--- event {} ---\n", i + 1));
        for line in chunk {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out
}

/// Render every ledger entry in a human-readable, one-entry-per-line format.
///
/// Each entry is prefixed with a numbered heading and indented:
///
/// ```text
/// --- ledger entry 1 ---
///   key-xdr => entry-xdr ttl=<live_until>
/// --- ledger entry 2 ---
///   ...
/// ```
///
/// Built from [`render_ledger_state`]. Use this in assertion messages so
/// screen readers see one entry per line.
pub fn render_ledger_state_readable(env: &Env) -> String {
    let rows = render_ledger_state(env);
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        out.push_str(&format!("--- ledger entry {} ---\n", i + 1));
        out.push_str(&format!("  {row}\n"));
    }
    out
}

/// 64-bit FNV-1a. Used for compact per-step state digests; hand-rolled so the
/// output is stable across toolchains and build profiles (unlike
/// `std::hash::DefaultHasher`, whose algorithm is unspecified).
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Hash a single event's rendered lines once and return the digest for reuse.
///
/// The conformance harness compares many assertions against the same event;
/// walking the buffer once here (instead of re-hashing per assertion) keeps the
/// digest values identical to [`fnv1a64`] while avoiding repeated work.
pub fn event_digest(lines: &[String]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for line in lines {
        for &b in line.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Line-oriented diff between an expected and actual rendering, marking each
/// differing line with `-` (expected) / `+` (actual). Returns `None` when the
/// two are identical.
pub fn line_diff(expected: &str, actual: &str) -> Option<String> {
    if expected == actual {
        return None;
    }
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = actual.lines().collect();
    let mut out = String::new();
    for i in 0..exp.len().max(act.len()) {
        match (exp.get(i), act.get(i)) {
            (Some(e), Some(a)) if e == a => out.push_str(&format!("  {e}\n")),
            (e, a) => {
                if let Some(e) = e {
                    out.push_str(&format!("- {e}\n"));
                }
                if let Some(a) = a {
                    out.push_str(&format!("+ {a}\n"));
                }
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::xdr::{ScError, ScErrorCode, ScErrorType};

    #[test]
    fn render_scval_unknown_variant_is_deterministic_placeholder() {
        // `ScVal::Error` is not handled explicitly by `render_scval`; it must
        // render as a stable placeholder instead of panicking.
        let v = ScVal::Error(ScError::Contract(1));
        let first = render_scval(&v);
        let second = render_scval(&v);
        assert_eq!(first, second, "placeholder must be deterministic");
        assert_eq!(first, "<unknown:Error>");
    }

    #[test]
    fn render_scval_unknown_variant_names_are_stable() {
        let v = ScVal::Error(ScError::WasmVm(ScErrorCode::InvalidAction));
        assert_eq!(render_scval(&v), "<unknown:Error>");
        let _ = ScErrorType::Contract;
    }
}
