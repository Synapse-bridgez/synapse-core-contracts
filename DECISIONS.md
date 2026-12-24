# Decisions

## PauseState transition rules

`PauseState` (defined in `src/types.rs`) is part of the public surface and its
serialized representation must remain stable so existing stored state still
deserializes. The legal transitions are:

- `Active -> Paused` (pausing an active contract)
- `Paused -> Active` (resuming a paused contract)

All other transitions are illegal and are rejected by the pause entry point in
`src/lib.rs` with a typed `ContractError` rather than a panic. In particular, a
contract that is already `Paused` cannot be paused again, and a contract that is
already `Active` cannot be resumed again.
