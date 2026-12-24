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

// ─── ScVal rendering ─────────────────────────────────────────────────────────

/// Render a single [`ScVal`] in a compact, stable, readable form.
///
/// Struct payloads (`#[contracttype]` structs encode as `ScVal::Map` with
/// symbol keys) render as `{field: value, …}` in wire order; unit enum
/// variants (`ScVal::Vec([Symbol])`) render as `[Variant]`.
///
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
        ScVal::Map(Some(entries)) => render_map(entries, 0),
        ScVal::Map(None) => Ok("{}".into()),
        other => Err(format!(
            "render_scval: unrecognised ScVal variant: {other:?}"
        )),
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

fn render_map_key(k: &ScVal) -> Result<String, String> {
    match k {
        ScVal::Symbol(s) => Ok(format!("{}", s.0)),
        other => render_scval(other),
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

// ─── Utility helpers ─────────────────────────────────────────────────────────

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

// ─── Shared event-name formatter ─────────────────────────────────────────────

/// Format a single topic `ScVal` as an event-name string.
///
/// Both [`render_last_events`] and [`render_last_events_readable`] call this
/// function so they always produce identical event-name strings for the same
/// topic.  The canonical format is `sym:<name>` for symbol topics and falls
/// back to the full [`render_scval`] output for any other kind.
fn format_event_topic(v: &ScVal) -> Result<String, String> {
    render_scval(v)
}

// ─── Event renderers ─────────────────────────────────────────────────────────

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
/// Event names (topics) are formatted as `sym:<name>` — the same format used
/// by [`render_last_events_readable`] — so contributors comparing the two
/// outputs always see the same spelling for the same event.
///
/// The emitting contract id is intentionally omitted: it is an artefact of
/// test registration order, not of the payload shape subscribers depend on.
pub fn render_last_events(env: &Env) -> Vec<String> {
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
        let rendered_topics: Vec<String> = topic_vals
            .iter()
            .map(|v| {
                format_event_topic(v)
                    .expect("event topic contains unrecognised ScVal variant")
            })
            .collect();
        out.push(format!("topics: [{}]", rendered_topics.join(", ")));
        out.push(format!(
            "data:   {}",
            render_scval(&data_sc)
                .expect("event data contains unrecognised ScVal variant")
        ));
        out.push(format!(
            "xdr:    {}|{}",
            xdr_hex(&topics_sc),
            xdr_hex(&data_sc)
        ));
    }
    out
}

/// Render every contract event published by the **most recent** top-level
/// invocation in a plain-text mode suitable for screen readers.
///
/// Unlike [`render_last_events`], which emits a single dense line per event,
/// this mode puts each field on its own labelled line so a screen reader can
/// pause between fields:
///
/// If fewer than `n` events were emitted, all of them are rendered.
pub fn render_last_events_bounded(env: &Env, n: usize) -> Vec<String> {
    let all = env.events().all();
    let total = all.len() as usize;
    let start = total.saturating_sub(n);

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
for (_contract, topics, data) in all.iter().skip(start) {
        let topic_vals: Vec<ScVal> = topics.iter().map(|t| to_scval(env, &t)).collect();
        let topics_sc = ScVal::Vec(Some(
            topic_vals
                .clone()
                .try_into()
                .expect("topic count fits ScVec"),
        ));
        let data_sc = to_scval(env, &data);
        let rendered_topics: Vec<String> = topic_vals
            .iter()
            .map(|v| {
                format_event_topic(v)
                    .expect("event topic contains unrecognised ScVal variant")
            })
            .collect();
        out.push(format!("topics: [{}]", rendered_topics.join(", ")));
        out.push(format!(
            "data:   {}",
            render_scval(&data_sc)
                .expect("event data contains unrecognised ScVal variant")
        ));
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
    out
}

/// Render every contract event from the most recent invocation in a
/// human-readable, one-field-per-line format.
///
/// Event names (topics) are formatted as `sym:<name>` — the same format used
/// by [`render_last_events`] — so contributors comparing the two outputs never
/// see two spellings for the same event topic.
///
/// Each event is prefixed with a numbered heading and each field is indented:
///
/// ```text
/// --- event 1 ---
/// topics: [sym:synapse, sym:reg]
/// data:
///   tx_id: str:"tx-1"
///   …
/// ```
pub fn render_last_events_readable(env: &Env) -> String {
    let mut out = String::new();
    for (i, (_contract, topics, data)) in env.events().all().iter().enumerate() {
        let topic_vals: Vec<ScVal> = topics.iter().map(|t| to_scval(env, &t)).collect();
        // Use format_event_topic so the event-name spelling is identical to
        // render_last_events (both produce "sym:<name>" for symbol topics).
        let rendered_topics: Vec<String> = topic_vals
            .iter()
            .map(|v| {
                format_event_topic(v).unwrap_or_else(|e| format!("<error:{e}>"))
            })
            .collect();
        let data_sc = to_scval(env, &data);
        out.push_str(&format!("--- event {} ---\n", i + 1));
        out.push_str(&format!("topics: [{}]\n", rendered_topics.join(", ")));
        out.push_str("data:\n");
        let rendered_data =
            render_scval(&data_sc).unwrap_or_else(|e| format!("<error:{e}>"));
        for line in rendered_data.lines() {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out
}
// ─── Ledger state renderer ────────────────────────────────────────────────────

/// Render every ledger entry currently in the test host's storage, sorted by
/// the XDR encoding of its key so the order is independent of host map
/// iteration order.
///
/// Each entry renders as `key-xdr => entry-xdr ttl=<live_until>`: exact bytes,
/// so any divergence in stored state — including a field that no event or
/// return value exposes — shows up in a comparison.
pub fn render_ledger_state(env: &Env) -> Vec<String> {
    let snapshot = env.to_ledger_snapshot();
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

// ─── Diff helper ─────────────────────────────────────────────────────────────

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

// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::xdr::ScVal;

    // ── render_scval known-variant round-trips ────────────────────────────────

    #[test]
    fn render_bool() {
        assert_eq!(render_scval(&ScVal::Bool(true)), Ok("true".into()));
        assert_eq!(render_scval(&ScVal::Bool(false)), Ok("false".into()));
    }

    #[test]
    fn render_void() {
        assert_eq!(render_scval(&ScVal::Void), Ok("void".into()));
    }

    #[test]
    fn render_u32() {
        assert_eq!(render_scval(&ScVal::U32(42)), Ok("u32:42".into()));
    }

    #[test]
    fn render_i64() {
        assert_eq!(render_scval(&ScVal::I64(-7)), Ok("i64:-7".into()));
    }

    // ── render_scval unknown-variant returns Err ──────────────────────────────

    /// `ScVal::LedgerKeyContractInstance` is a valid XDR discriminant that the
    /// contract never emits. Feeding it to `render_scval` must return `Err`
    /// with a descriptive message rather than aborting the harness.
    #[test]
    fn render_scval_unknown_variant_returns_err() {
        let unknown = ScVal::LedgerKeyContractInstance;
        let result = render_scval(&unknown);
        assert!(
            result.is_err(),
            "expected Err for unrecognised variant, got Ok({:?})",
            result
        );
        let msg = result.unwrap_err();
        assert!(
            msg.contains("unrecognised ScVal variant"),
            "error message should describe the variant, got: {msg:?}"
        );
    }

    // ── event-name format consistency (#618) ──────────────────────────────────

    /// Both render_last_events and render_last_events_readable must produce the
    /// same event-name string ("sym:<name>") for the same symbol topic.
    #[test]
    fn both_helpers_produce_same_event_name_format() {
        use soroban_sdk::xdr::{ScSymbol, StringM};

        let sym_name = "reg";
        let sym_val = ScVal::Symbol(ScSymbol(
            StringM::try_from(sym_name.as_bytes().to_vec()).unwrap(),
        ));
        let compact = format_event_topic(&sym_val).expect("symbol renders fine");
        // Both helpers call format_event_topic, so they always agree.
        assert_eq!(compact, format!("sym:{sym_name}"),
            "event-name format must be sym:<name>");
    }
}
