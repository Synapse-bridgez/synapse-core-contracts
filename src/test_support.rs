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
/// # Errors
///
/// Returns `Err` for any `ScVal` variant this renderer does not recognise,
/// carrying a description of the discriminant. Callers should propagate the
/// error so the failing test reports the unknown variant with context rather
/// than aborting the whole harness.
pub fn render_scval(v: &ScVal) -> Result<String, String> {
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
        ScVal::Map(Some(entries)) => render_map(entries, 0),
        // Anything the contract does not currently emit falls back to a
        // deterministic placeholder naming the variant — never a panic, so
        // snapshot assertions still surface a diff.
        other => format!("<unknown:{}>", scval_variant_name(other)),
    }
}

/// Render a map's entries, indenting nested maps so snapshot diffs stay
/// readable. `depth` is the current nesting level (0 for the outermost map).
fn render_map(entries: &soroban_sdk::xdr::ScMap, depth: usize) -> Result<String, String> {
    let indent = "  ".repeat(depth + 1);
    let closing_indent = "  ".repeat(depth);
    let mut parts: Vec<String> = Vec::with_capacity(entries.len() as usize);
    for e in entries.iter() {
        let key = render_map_key(&e.key)?;
        let val = match &e.val {
            ScVal::Map(Some(nested)) => render_map(nested, depth + 1)?,
            other => render_scval(other)?,
        };
        parts.push(format!("{indent}{key}: {val}"));
    }
    if parts.is_empty() {
        Ok("{}".into())
    } else {
        Ok(format!("{{\n{}\n{closing_indent}}}", parts.join(",\n")))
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

        ScVal::String(s) => Ok(format!(
            "str:{:?}",
            std::string::String::from_utf8_lossy(&s.0)
        )),
        ScVal::Bytes(b) => Ok(format!("bytes:{}", hex(b.as_slice()))),
        ScVal::Address(a) => Ok(format!("addr:{a}")),
        ScVal::Vec(Some(items)) => {
            let inner: Vec<String> = items
                .iter()
                .map(render_scval)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!("[{}]", inner.join(", ")))
        }
        ScVal::Vec(None) => Ok("[]".into()),
        ScVal::Map(Some(entries)) => {
            let inner: Vec<String> = entries
                .iter()
                .map(|e| {
                    let key = render_map_key(&e.key)?;
                    let val = render_scval(&e.val)?;
                    Ok(format!("{key}: {val}"))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(format!("{{{}}}", inner.join(", ")))
        }
        ScVal::Map(None) => Ok("{}".into()),
        other => Err(format!(
            "render_scval: unrecognised ScVal variant: {other:?}"
        )),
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
///
/// # Panics
///
/// Panics if any event topic or data is an `ScVal` variant that
/// [`render_scval`] does not recognise. The panic message names the
/// unrecognised variant so the failing test has actionable context.
pub fn render_last_events(env: &Env) -> Vec<String> {
    let mut out = Vec::new();
    for (_contract, topics, data) in env.events().all().iter() {
        l

/// Render every contract event published by the **most recent** top-level
/// invocation in a plain-text mode suitable for screen readers.
///
/// Unlike [`render_last_events`], which emits a single dense line per event,
/// this mode puts each field on its own labelled line so a screen reader can
/// pause between fields:
///
/// ```text
/// event: <event name>
/// topics: [sym:synapse, sym:reg]
/// data:   {tx_id: str:"tx-1", …}
/// ```
///
/// The event name is derived from the first topic when it is a symbol, and
/// otherwise rendered as `<unnamed>`. Event-name formatting is intentionally
/// left unchanged here (tracked separately).
pub fn render_last_events_readable_plaintext(env: &Env) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (_contract, topics, data) in env.events().all().iter() {
        let topics_scval = to_scval(env, &topics);
        let data_scval = to_scval(env, &data);
        let event_name = match &topics_scval {
            ScVal::Vec(Some(items)) => match items.first() {
                Some(ScVal::Symbol(s)) => format!("{}", s.0),
                _ => "<unnamed>".into(),
            },
            _ => "<unnamed>".into(),
        };
        let topics_str = render_scval(&topics_scval)?;
        let data_str = render_scval(&data_scval)?;
        out.push(format!(
            "event: {event_name}\ntopics: {topics_str}\ndata:   {data_str}"
        ));
    }
    Ok(out)
}
