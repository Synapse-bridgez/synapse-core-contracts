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
/// Both a human-readable form (topics and data lines) and the raw XDR bytes
/// as hex (the `xdr:` line) are included in every event's output.
/// Use this function when you need the complete, canonical rendering for
/// snapshot comparison or profile-diff tracing.
///
/// The emitting contract id is intentionally omitted: it is an artefact of
/// test registration order, not of the payload shape subscribers depend on.
///
/// # Panics
///
/// Panics if any event topic or data is an `ScVal` variant that
/// [`render_scval`] does not recognise. The panic message names the
/// unrecognised variant so the failing test has actionable context.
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
            .map(|v| render_scval(v).expect("event topic contains unrecognised ScVal variant"))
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

/// Render only the last `n` contract events published by the **most recent**
/// top-level invocation, in emission order.
///
/// Produces exactly the same output as [`render_last_events`] would for the
/// final `n` events, but avoids materialising and rendering the full event
/// history when a caller only asserts on the tail (e.g. the single most
/// recent event).
///
/// If fewer than `n` events were emitted, all of them are rendered.
pub fn render_last_events_bounded(env: &Env, n: usize) -> Vec<String> {
    let all = env.events().all();
    let total = all.len() as usize;
    let start = total.saturating_sub(n);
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
            .map(|v| render_scval(v).expect("event topic contains unrecognised ScVal variant"))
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

/// Canonical alias for [`render_last_events`].
///
/// Both functions produce the same output: readable topics/data lines
/// followed by the raw `xdr:` line for each event. This alias exists so
/// call sites that only care about the human-readable portion can be
/// written with a name that makes their intent obvious, without
/// introducing a second implementation that could drift.
///
/// Prefer [`render_last_events`] in snapshot and diff contexts where the
/// XDR bytes are part of the contract; use this alias where the caller
/// explicitly wants to signal "I am reading events for human inspection."
pub fn render_last_events_readable(env: &Env) -> Vec<String> {
    render_last_events(env)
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

/// Extract the event kind label from an event's topics for use in readable output.
///
/// For standard Synapse events the topics are `[sym:synapse, sym:<kind>]`; this
/// returns `sym:<kind>` as the label. If only one topic is present it is used
/// directly. If there are no topics the event has no name in the topics and
/// the caller must use a fallback label derived from the event type.
fn event_kind_label(topic_vals: &[ScVal]) -> String {
    match topic_vals {
        // Two-topic convention: [namespace, kind] — use the kind (index 1).
        [_, kind] => render_scval(kind).unwrap_or_else(|_| "<unknown-kind>".into()),
        // Single topic: use it directly.
        [only] => render_scval(only).unwrap_or_else(|_| "<unknown-kind>".into()),
        // No topics: cannot derive a name from topics.
        [] => String::new(),
        // Three or more topics: join all as the label.
        many => {
            let parts: Vec<String> = many
                .iter()
                .map(|v| render_scval(v).unwrap_or_else(|_| "<unknown>".into()))
                .collect();
            parts.join(", ")
        }
    }
}

/// Return the name of the first field that differs between two rendered data
/// `ScVal::Map` values, or `None` when both are identical or either is not a
/// map.
///
/// Both `expected` and `actual` are expected to be `ScVal::Map` with
/// `ScVal::Symbol` keys (the encoding produced by `#[contracttype]` structs).
/// Fields are compared in wire order; the first diverging field name is
/// returned.
///
/// Used by [`first_differing_event_field`] to surface the field name in
/// snapshot failure messages so a screen-reader user hears the actionable
/// location before the full dump.
pub fn differing_field(expected: &ScVal, actual: &ScVal) -> Option<String> {
    let (exp_entries, act_entries) = match (expected, actual) {
        (ScVal::Map(Some(e)), ScVal::Map(Some(a))) => (e, a),
        _ => return None,
    };
    // Compare field by field in wire order. If the maps have different lengths,
    // the first "missing" position counts as a difference.
    let max_len = exp_entries.len().max(act_entries.len()) as usize;
    for i in 0..max_len {
        let exp_entry = exp_entries.get(i as u32);
        let act_entry = act_entries.get(i as u32);
        match (exp_entry, act_entry) {
            (Some(e), Some(a)) => {
                if e.key != a.key || e.val != a.val {
                    // Return the key from whichever side has one.
                    let key = render_map_key(&e.key)
                        .unwrap_or_else(|_| render_map_key(&a.key).unwrap_or_else(|_| format!("field[{i}]")));
                    return Some(key);
                }
            }
            (Some(e), None) => {
                let key = render_map_key(&e.key).unwrap_or_else(|_| format!("field[{i}]"));
                return Some(key);
            }
            (None, Some(a)) => {
                let key = render_map_key(&a.key).unwrap_or_else(|_| format!("field[{i}]"));
                return Some(key);
            }
            (None, None) => {}
        }
    }
    None
}

/// Scan two rendered event line-lists and return the index of the first event
/// where the lines differ, together with the name of the first differing field
/// when the data lines are maps.
///
/// Each event occupies exactly 3 lines (topics / data / xdr) in the snapshot
/// fixture, preceded by an arbitrary number of `#`-comment header lines
/// (which are identical between expected and actual and are skipped). The
/// event index is counted among the non-comment, non-empty lines only.
///
/// Returns `None` when the two lists are identical.
///
/// # Screen-reader output
///
/// The index and field name are emitted *before* the full dump so the most
/// actionable information is announced first. This satisfies issue #608.
pub fn first_differing_event_field(
    expected: &[String],
    actual: &[String],
) -> Option<(usize, Option<String>)> {
    const LINES_PER_EVENT: usize = 3;
    let max_len = expected.len().max(actual.len());
    // Count the event-data lines seen so far (skipping comment/empty lines).
    let mut event_line_count: usize = 0;
    for i in 0..max_len {
        let exp_line = expected.get(i).map(String::as_str);
        let act_line = actual.get(i).map(String::as_str);
        // Skip comment lines (fixture headers like "# event snapshot: …").
        let is_comment = exp_line.map_or(false, |l| l.starts_with('#'))
            || act_line.map_or(false, |l| l.starts_with('#'));
        // Skip lines that are identical on both sides and are comments/empty.
        if is_comment && exp_line == act_line {
            continue;
        }
        if exp_line != act_line {
            let event_idx = event_line_count / LINES_PER_EVENT;
            // If this is a data line (position 1 within the 3-line block),
            // try to extract the differing field name.
            let field_name = if event_line_count % LINES_PER_EVENT == 1 {
                let exp_data = exp_line.and_then(|l| l.strip_prefix("data:   "));
                let act_data = act_line.and_then(|l| l.strip_prefix("data:   "));
                field_name_from_rendered_maps(exp_data, act_data)
            } else {
                None
            };
            return Some((event_idx, field_name));
        }
        event_line_count += 1;
    }
    None
}

/// Extract the first differing field name by comparing two rendered map
/// strings of the form `{key: value, key: value, …}`.
///
/// This operates on the already-rendered strings rather than the original
/// `ScVal`s; it is used as a best-effort hint in failure messages.
fn field_name_from_rendered_maps(expected: Option<&str>, actual: Option<&str>) -> Option<String> {
    let exp = expected?;
    let act = actual?;
    // Parse out key names from the flat `{k: v, k: v}` format.
    let exp_keys = extract_map_keys(exp);
    let act_keys = extract_map_keys(act);
    // Find first position where keys or values diverge.
    let max = exp_keys.len().max(act_keys.len());
    for i in 0..max {
        match (exp_keys.get(i), act_keys.get(i)) {
            (Some((ek, ev)), Some((ak, av))) => {
                if ek != ak || ev != av {
                    return Some(ek.clone());
                }
            }
            (Some((k, _)), None) | (None, Some((k, _))) => return Some(k.clone()),
            (None, None) => {}
        }
    }
    None
}

/// Parse a rendered `{key: value, key: value, …}` string into a list of
/// `(key, value)` pairs.
///
/// This is a best-effort parser for the compact flat format produced by
/// [`render_scval`] for maps (not the indented multi-line format). Nested
/// braces are treated as opaque value content.
fn extract_map_keys(s: &str) -> Vec<(String, String)> {
    let inner = s
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(s);
    let mut pairs = Vec::new();
    // Split on ", " at depth 0 (not inside nested braces/brackets).
    let mut depth = 0usize;
    let mut start = 0;
    let bytes = inner.as_bytes();
    let mut segments: Vec<&str> = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' | b'[' | b'(' => depth += 1,
            b'}' | b']' | b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                segments.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    segments.push(&inner[start..]);
    for seg in segments {
        let seg = seg.trim();
        if let Some(colon) = seg.find(": ") {
            let key = seg[..colon].trim().to_string();
            let val = seg[colon + 2..].trim().to_string();
            pairs.push((key, val));
        }
    }
    pairs
}

/// Render every contract event from the most recent invocation in a
/// human-readable, one-field-per-line format intended for screen-reader use.
///
/// Each event is prefixed with a numbered heading and the event kind, then
/// each field of the data payload is rendered on its own indented line:
///
/// ```text
/// --- event 0 (sym:reg) ---
///   tx_id: str:"tx-1"
///   amount: i128:1000
///   …
/// ```
///
/// **Topic-less events** (#609): when an event has no topics (so no kind can
/// be derived from them), a labelled placeholder is emitted that identifies
/// the event by its data type rather than falling back to raw XDR bytes.
/// The raw XDR bytes remain available in the non-readable renderer
/// ([`render_last_events`]).
///
/// The event index is printed in the heading so a screen-reader user hears
/// the position before the content, matching the summary line emitted on
/// mismatch by the snapshot helpers.
pub fn render_last_events_readable(env: &Env) -> String {
    let mut out = String::new();
    for (idx, (_contract, topics, data)) in env.events().all().iter().enumerate() {
        let topic_vals: Vec<ScVal> = topics.iter().map(|t| to_scval(env, &t)).collect();
        let data_sc = to_scval(env, &data);

        if topic_vals.is_empty() {
            // Issue #609: label topic-less events with the data type name
            // instead of dumping raw XDR bytes, so the event is identifiable.
            let data_type = scval_type_label(&data_sc);
            out.push_str(&format!(
                "--- event {idx} (no topics; data type: {data_type}) ---\n"
            ));
            render_scval_fields_readable(&data_sc, &mut out);
        } else {
            let kind = event_kind_label(&topic_vals);
            out.push_str(&format!("--- event {idx} ({kind}) ---\n"));
            render_scval_fields_readable(&data_sc, &mut out);
        }
    }
    out
}

/// Return a short label for the top-level type of an `ScVal`, used as the
/// placeholder kind for topic-less events in [`render_last_events_readable`].
fn scval_type_label(v: &ScVal) -> &'static str {
    match v {
        ScVal::Bool(_) => "bool",
        ScVal::Void => "void",
        ScVal::Error(_) => "error",
        ScVal::U32(_) => "u32",
        ScVal::I32(_) => "i32",
        ScVal::U64(_) => "u64",
        ScVal::I64(_) => "i64",
        ScVal::Timepoint(_) => "timepoint",
        ScVal::Duration(_) => "duration",
        ScVal::U128(_) => "u128",
        ScVal::I128(_) => "i128",
        ScVal::U256(_) => "u256",
        ScVal::I256(_) => "i256",
        ScVal::Bytes(_) => "bytes",
        ScVal::String(_) => "string",
        ScVal::Symbol(_) => "symbol",
        ScVal::Vec(_) => "vec",
        ScVal::Map(_) => "map",
        ScVal::Address(_) => "address",
        ScVal::LedgerKeyContractInstance => "LedgerKeyContractInstance",
        ScVal::LedgerKeyNonce(_) => "LedgerKeyNonce",
        ScVal::ContractInstance(_) => "ContractInstance",
    }
}

/// Append a human-readable rendering of `v`'s fields to `out`, indented by
/// two spaces per line.
///
/// For map values (the common case for `#[contracttype]` struct payloads) each
/// field is a separate line. For scalar values a single indented line is
/// appended.
fn render_scval_fields_readable(v: &ScVal, out: &mut String) {
    match v {
        ScVal::Map(Some(entries)) => {
            for e in entries.iter() {
                let key = render_map_key(&e.key).unwrap_or_else(|_| "<unknown-key>".into());
                let val = render_scval(&e.val).unwrap_or_else(|_| "<unknown-val>".into());
                out.push_str(&format!("  {key}: {val}\n"));
            }
        }
        other => {
            let rendered = render_scval(other).unwrap_or_else(|_| "<unknown>".into());
            out.push_str(&format!("  {rendered}\n"));
        }
    }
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

    // ── first_differing_event_field ────────────────────────────────────────────

    #[test]
    fn first_differing_event_field_identical_returns_none() {
        let lines: Vec<String> = vec![
            "topics: [sym:synapse, sym:reg]".into(),
            "data:   {amount: i128:1000, tx_id: str:\"tx-1\"}".into(),
            "xdr:    aabb|ccdd".into(),
        ];
        assert_eq!(first_differing_event_field(&lines, &lines), None);
    }

    #[test]
    fn first_differing_event_field_detects_data_field() {
        let expected: Vec<String> = vec![
            "topics: [sym:synapse, sym:reg]".into(),
            "data:   {amount: i128:1000, tx_id: str:\"tx-1\"}".into(),
            "xdr:    aabb|ccdd".into(),
        ];
        let actual: Vec<String> = vec![
            "topics: [sym:synapse, sym:reg]".into(),
            "data:   {amount: i128:1001, tx_id: str:\"tx-1\"}".into(),
            "xdr:    aabb|eeff".into(),
        ];
        let result = first_differing_event_field(&expected, &actual);
        assert!(result.is_some(), "expected Some, got None");
        let (idx, field) = result.unwrap();
        assert_eq!(idx, 0, "first event (index 0) should differ");
        assert_eq!(field.as_deref(), Some("amount"), "field 'amount' differs");
    }

    #[test]
    fn first_differing_event_field_reports_second_event() {
        let event0_exp: Vec<String> = vec![
            "topics: [sym:synapse, sym:status]".into(),
            "data:   {tx_id: str:\"tx-1\"}".into(),
            "xdr:    aa|bb".into(),
        ];
        let event1_exp: Vec<String> = vec![
            "topics: [sym:synapse, sym:done]".into(),
            "data:   {tx_id: str:\"tx-1\", stellar_tx_hash: str:\"abc\"}".into(),
            "xdr:    cc|dd".into(),
        ];
        let event1_act: Vec<String> = vec![
            "topics: [sym:synapse, sym:done]".into(),
            "data:   {tx_id: str:\"tx-1\", stellar_tx_hash: str:\"xyz\"}".into(),
            "xdr:    cc|ee".into(),
        ];
        let mut expected = event0_exp.clone();
        expected.extend(event1_exp);
        let mut actual = event0_exp;
        actual.extend(event1_act);
        let result = first_differing_event_field(&expected, &actual);
        assert!(result.is_some());
        let (idx, field) = result.unwrap();
        assert_eq!(idx, 1, "second event (index 1) should differ");
        assert_eq!(field.as_deref(), Some("stellar_tx_hash"));
    }

    // ── differing_field ────────────────────────────────────────────────────────

    #[test]
    fn differing_field_non_map_returns_none() {
        assert_eq!(
            differing_field(&ScVal::Void, &ScVal::Void),
            None,
            "identical scalars: no field name"
        );
    }

    // ── extract_map_keys ───────────────────────────────────────────────────────

    #[test]
    fn extract_map_keys_parses_flat_map() {
        let pairs = extract_map_keys("{amount: i128:1000, tx_id: str:\"tx-1\"}");
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "amount");
        assert_eq!(pairs[1].0, "tx_id");
    }

    #[test]
    fn extract_map_keys_handles_nested_braces() {
        // Value containing nested braces must not split on the inner comma.
        let pairs = extract_map_keys("{status: [sym:Done], tx_id: str:\"t\"}");
        assert_eq!(pairs.len(), 2, "should have 2 pairs, got: {pairs:?}");
        assert_eq!(pairs[0].0, "status");
        assert_eq!(pairs[1].0, "tx_id");
    }

    // ── render_last_events_readable topic-less events (#609) ──────────────────

    #[test]
    fn readable_topicless_event_uses_data_type_label() {
        // Build an env and emit a topic-less event directly.
        use soroban_sdk::Env;
        let env = Env::default();
        let contract_id = env.register(
            crate::SynapseCoreContract,
            (),
        );
        // Emit a topic-less event from inside the contract context.
        env.as_contract(&contract_id, || {
            env.events().publish((), soroban_sdk::Val::VOID);
        });
        let readable = render_last_events_readable(&env);
        // Must not contain raw XDR hex; must name the data type.
        assert!(
            !readable.contains("0000"),
            "readable output must not contain raw XDR hex: {readable}"
        );
        assert!(
            readable.contains("no topics"),
            "readable output must label topic-less events: {readable}"
        );
    }
}
