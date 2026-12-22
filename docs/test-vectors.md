# Test vectors for independent replay

[`test-vectors.json`](../test-vectors.json) is a curated set of contract
scenarios in a tooling-agnostic JSON format. It lets an external auditor
check the deployed contract's behaviour with **their own** tooling, without
running or trusting this repository's Rust test suite.

The set is deliberately small: 38 vectors that cover the core happy paths,
auth boundaries, state-machine edges, and the fee and treasury accounting
paths. It is not a dump of every test.

---

## Regenerating

The vectors are defined in
[`tools/export-test-vectors/src/main.rs`](../tools/export-test-vectors/src/main.rs).
That crate is standalone and is not part of the contract build.
It serializes the curated expectations below; it does not execute the contract
or verify those expectations against the current implementation. Validate
behavior with the contract test suite and review vector changes when behavior
changes.

```bash
cd tools/export-test-vectors
cargo run -- --pretty > ../../test-vectors.json
```

The exporter accepts `--pretty` (pretty-print the JSON output) and `--help`
(print usage). Running it with no arguments or with an unrecognised argument
prints a usage line to stderr and exits non-zero.
Run `cargo run -- --help` (or `-h`) to print the accepted arguments and exit
with status 0. Passing an unknown argument prints the same usage block to
stderr and exits with a non-zero status, so CI scripts fail fast on typos.
Invoking the tool with no arguments keeps the default behaviour.

Vectors are serialised incrementally as they are produced, in a fixed
registration order, so the output ordering is stable and diffs stay small.
Output is deterministic because all maps are key-sorted. Commit the
regenerated file together with any change to the tool, and review the diff
the same way as code.

The tool serialises every vector into memory before writing the output file.
If any vector fails to serialise, the run aborts with a non-zero exit status,
the error names the failing vector, and the previous `test-vectors.json` is
left untouched — a truncated export is never reported as a success.

---

## File format (`schema_version: 1`)

Top level:

| Field | Type | Meaning |
|-------|------|---------|
| `schema_version` | number | Version of **this JSON format**. Incremented on any breaking change to the fields below. Currently `1`. |
| `contract_version` | string | Contract semver the vectors were written against (e.g. `"0.1.0"`). |
| `description` | string | Free-text summary of the vector set. |
| `reference_docs` | string[] | Repo-relative documents that define the expected behaviour. |
| `vectors` | Vector[] | The scenarios, in declaration order. |

Each vector (`TestVector` in the exporter):

| Field | Type | Meaning |
|-------|------|---------|
| `id` | string | Stable identifier (`<area>-NNN`). IDs are never reused. |
| `description` | string | Intent of the scenario, in one line. |
| `category` | string | `initialisation`, `validation`, `auth`, `idempotency`, `lifecycle`, `fee`, `treasury`, `pause`, `admin`, `upgrade`. |
| `entry_point` | string | Contract function to invoke. |
| `inputs` | object | Argument name → value, using the contract's argument names. |
| `pre_state` | object | Conditions that must hold **before** the call (see below). |
| `expected_result` | string | `"ok"` for a successful call with no return value; `"ok:<json_value>"` for a successful call that returns a value (the return value is JSON-encoded and appended after the colon, e.g. `"ok:\"tx-uuid-001\""`); `"err:<ContractError variant>"` for a contract-level error; or `"err:auth_error"` for a host-level auth failure (not a `ContractError`). |
| `expected_events` | object[] | Each entry is `{ "topics": ["synapse", "<name>"], "present": bool }`. `present: false` asserts the event is **not** emitted. An empty array means no event assertions are made for this vector. |
| `expected_state` | object | Conditions that must hold **after** the call. An empty object means no post-state assertions. |
| `notes` | string[] | Cross-references to THREAT_MODEL.md IDs (F-xx, R-xx, I-xx), issues, and error codes. |

### Example

The following is an excerpt from `test-vectors.json` showing one lifecycle vector and one error vector:

```json
{
  "schema_version": 1,
  "contract_version": "0.1.0",
  "description": "Language-agnostic test vectors for synapse-core-contract. ...",
  "reference_docs": ["THREAT_MODEL.md", "EVENTS.md", "..."],
  "vectors": [
    {
      "id": "reg-001",
      "description": "register_callback() with valid payload — creates Pending transaction",
      "category": "lifecycle",
      "entry_point": "register_callback",
      "inputs": {
        "amount": "1000000",
        "anchor_transaction_id": "anchor-001",
        "asset_code": "USDC",
        "asset_issuer": "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ",
        "callback_status": "pending_external",
        "callback_type": "Deposit",
        "idempotency_key": "idem-001",
        "stellar_account": "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ",
        "transaction_id": "tx-uuid-001"
      },
      "pre_state": {
        "idempotency_known": false,
        "initialized": true,
        "paused": false,
        "transaction_exists": false
      },
      "expected_result": "ok:\"tx-uuid-001\"",
      "expected_events": [
        { "topics": ["synapse", "reg"], "present": true }
      ],
      "expected_state": {
        "idempotency_key_recorded": true,
        "transaction.failure_reason": "",
        "transaction.status": "Pending",
        "transaction.stellar_tx_hash": ""
      },
      "notes": [
        "I-01: transaction created in Pending state",
        "I-10: stellar_tx_hash empty until Completed",
        "I-11: failure_reason empty until Failed"
      ]
    },
    {
      "id": "init-002",
      "description": "initialize() called twice — returns AlreadyInitialised",
      "category": "initialisation",
      "entry_point": "initialize",
      "inputs": {
        "admin": "<admin_address>",
        "relay_signer": "<relay_address>"
      },
      "pre_state": { "initialized": true },
      "expected_result": "err:AlreadyInitialised",
      "expected_events": [
        { "topics": ["synapse", "init"], "present": false }
      ],
      "expected_state": {},
      "notes": ["ContractError::AlreadyInitialised = 1"]
    }
  ]
}
```

### Value encoding

- **`i128` values are decimal strings** (e.g. `"1000000"`), because JSON
  numbers cannot represent `i128` exactly. `u32` and `bool` values are native
  JSON numbers/booleans. `null` JSON values mean the field or entry is absent.
- **`<placeholder>` strings** such as `<admin_address>`, `<relay_address>`, and
  `<destination_address>` stand for addresses you generate. The same
  placeholder within one vector means the same address.
- **`caller_is_admin` / `caller_is_relay`** in `pre_state` indicate whose
  signature authorises the call.
- **Dotted keys** (`transaction.status`, `pending_withdrawal.amount`) address
  a field of a stored struct, readable through the matching query
  (`get_transaction`, `pending_withdrawal`, …). `param.<name>` is the value
  of a param-registry entry (`get_param(<name>).value`), and `null` means
  the param is unset.
- A **string condition** such as `">= epoch_start + treasury_epoch_length"` for
  `ledger_sequence` describes a ledger position to reach before the call.

Error variants map to numeric codes in `src/types.rs` `ContractError`, and
the relevant code is repeated in `notes` (for example
`ContractError::WithdrawalProposalMismatch = 117`). Event payload fields are
specified in [`EVENTS.md`](../EVENTS.md).

---

## Worked example

The following is `init-001`, copied verbatim from the current
[`test-vectors.json`](../test-vectors.json):

```json
{
  "id": "init-001",
  "description": "initialize() with valid admin and relay — succeeds and sets state",
  "category": "initialisation",
  "entry_point": "initialize",
  "inputs": {
    "admin": "<admin_address>",
    "relay_signer": "<relay_address>"
  },
  "pre_state": {
    "initialized": false
  },
  "expected_result": "ok",
  "expected_events": [
    {
      "topics": [
        "synapse",
        "init"
      ],
      "present": true
    }
  ],
  "expected_state": {
    "admin": "<admin_address>",
    "initialized": true,
    "paused": false,
    "relay_signer": "<relay_address>",
    "schema_version": 1
  },
  "notes": [
    "THREAT_MODEL §4.1: double-init guard enforced",
    "I-08: contract must be initialised before state-mutating calls"
  ]
}
```

---

## Field Reference

This section describes every field that appears in `test-vectors.json`,
drawn from the struct definitions in
[`tools/export-test-vectors/src/main.rs`](../tools/export-test-vectors/src/main.rs).
Field names and types here are the authoritative source; the JSON example
above is illustrative.

### Top-level fields (`TestVectorFile`)

| Field | JSON type | Description |
|-------|-----------|-------------|
| `schema_version` | number | Version of the JSON format itself. Incremented on any breaking change to the per-vector fields. Currently `1`. |
| `contract_version` | string | Semver of the contract the vectors were written against (e.g. `"0.1.0"`). |
| `description` | string | Free-text summary of the vector set. |
| `reference_docs` | string[] | Repo-relative paths to documents that define expected behavior. |
| `vectors` | object[] | The test scenarios, in declaration order (see below). |

### Per-vector fields (`TestVector`)

| Field | JSON type | Description |
|-------|-----------|-------------|
| `id` | string | Stable, unique identifier in `<area>-NNN` format (e.g. `"init-001"`). IDs are never reused once assigned. |
| `description` | string | One-line human-readable intent of the scenario. |
| `category` | string | Functional area. One of: `initialisation`, `validation`, `auth`, `idempotency`, `lifecycle`, `fee`, `treasury`, `pause`, `admin`, `upgrade`. |
| `entry_point` | string | Contract function to invoke (matches the `#[contractimpl]` method name). |
| `inputs` | object | Argument name → value map. Keys are the argument names as declared in the entry point. See "Value encoding" above for type conventions. |
| `pre_state` | object | Conditions that must hold on-chain **before** the call. Keys use dotted notation for struct fields (e.g. `transaction.status`) and `param.<name>` for registry params. |
| `expected_result` | string | `"ok"` for a successful call with no return value; `"ok:<json_value>"` for a successful call that returns a value; `"err:<ContractError variant>"` for a contract-level error; `"err:auth_error"` for a host-level auth failure. |
| `expected_events` | object[] | List of event assertions. Each entry is `{ "topics": ["<t0>", "<t1>"], "present": bool }`. `present: true` asserts the event was emitted; `present: false` asserts it was **not** emitted. An empty array makes no event assertions. |
| `expected_state` | object | Conditions that must hold on-chain **after** the call. Same key notation as `pre_state`. An empty object makes no post-state assertions. |
| `notes` | string[] | Cross-references to `THREAT_MODEL.md` finding IDs (F-xx, R-xx, I-xx), issue numbers, error codes, and any other context useful to an auditor. |

### `expected_events` entry fields

| Field | JSON type | Description |
|-------|-----------|-------------|
| `topics` | string[] | The event topics as strings, e.g. `["synapse", "reg"]`. |
| `present` | boolean | `true` = this event must appear in the emitted events; `false` = this event must **not** appear. |

### Generation path

Vectors are generated by
[`tools/export-test-vectors/src/main.rs`](../tools/export-test-vectors/src/main.rs).
That file is the single source of truth for field names and types. The
`TestVectorFile` and `TestVector` structs there map directly to the fields
above. Run `cargo run -- --pretty > ../../test-vectors.json` from
`tools/export-test-vectors/` to regenerate; see the "Regenerating" section
above for details.
