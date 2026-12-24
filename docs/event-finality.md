# Event Finality & RPC Subscriber Guidance

> **Audience:** synapse-web event poller, Phase 2 Swap Engine, Phase 3 Cross-Chain Bridge,
> any off-chain indexer consuming `synapse-core-contract` events.  
> **Related:** [`EVENTS.md`](../EVENTS.md) — event catalogue and semver policy  
> **Coordination:** synapse-web teams should review §4 before modifying their RPC polling
> loop; flag discrepancies as issues in this repo.

---

## Table of Contents

1. [Stellar Finality Model](#1-stellar-finality-model)
2. [What "Confirmation Depth" Means on Stellar](#2-what-confirmation-depth-means-on-stellar)
3. [The Real Risk: RPC Lag, Not Reorgs](#3-the-real-risk-rpc-lag-not-reorgs)
4. [RPC Subscriber Operational Requirements](#4-rpc-subscriber-operational-requirements)
   - [4.1 Normal polling loop](#41-normal-polling-loop)
   - [4.2 Reconnect and gap recovery](#42-reconnect-and-gap-recovery)
   - [4.3 RPC retention window expiry](#43-rpc-retention-window-expiry)
   - [4.4 Deduplication](#44-deduplication)
5. [Relationship to Contract Idempotency Guarantees](#5-relationship-to-contract-idempotency-guarantees)
6. [Operational Checklist](#6-operational-checklist)
7. [References](#7-references)

---

## 1. Stellar Finality Model

### SCP is BFT: safety over liveness

The Stellar network reaches consensus using the
[Stellar Consensus Protocol (SCP)](https://developers.stellar.org/docs/learn/fundamentals/stellar-consensus-protocol),
a construction of Federated Byzantine Agreement (FBA). SCP is a **Byzantine
Fault Tolerant (BFT)** protocol that explicitly prioritises **safety over
liveness**:

> *"SCP prioritizes fault tolerance and safety over liveness. Because of
> prioritizing safety, blocks can sometimes get stuck while waiting for nodes
> to agree."*
> — [Stellar Docs: SCP](https://developers.stellar.org/docs/learn/fundamentals/stellar-consensus-protocol)

The safety property guarantees that **no two honest nodes ever confirm
different values for the same ledger sequence number**. Once a ledger is
confirmed (closed) by the network, that outcome is mathematically final.

### No rollbacks, no reorgs

Unlike Proof-of-Work chains (Bitcoin, pre-merge Ethereum) — where a longer
competing chain can invalidate previously observed blocks — **Stellar has no
concept of chain reorganisation**. A ledger that has been confirmed cannot be
rolled back. The moment `getEvents` returns an event in a closed ledger, that
event is permanent.

This is a key property that simplifies subscriber design significantly:
**there is no need to wait for multiple ledger confirmations before acting on
an event**.

### Ledger cadence

Ledgers close approximately every **5–6 seconds** on mainnet (average ~5 s;
see the [Stellar Network Dashboard](https://dashboard.stellar.org/)). A
subscriber polling once per ledger can achieve near-real-time event delivery
with a single-digit-second latency.

---

## 2. What "Confirmation Depth" Means on Stellar

On EVM-compatible chains, subscribers typically wait for N block confirmations
before treating an event as final, because a reorg of depth N is possible.
**This concept does not apply to Stellar.**

| Property | Ethereum PoW | Stellar SCP |
|---|---|---|
| Finality mechanism | Probabilistic (longer chain wins) | Deterministic BFT |
| Required confirmation depth | 6–64 blocks | **1 ledger (immediate)** |
| Reorg possible? | Yes | **No** |
| Rollback possible? | Yes (within N blocks) | **No** |

**Practical recommendation:** Treat any event returned by `getEvents` in a
closed ledger as **final at the moment it is returned**. Do not delay action
by waiting for additional ledgers.

The `ledger` field present in every Synapse Core event payload (e.g.,
`EventStatusChanged.ledger`) is the ledger sequence number at which the event
was emitted. It is informational and useful for ordering and audit purposes.
It does not represent a "pending" state that needs further confirmation.

---

## 3. The Real Risk: RPC Lag, Not Reorgs

Since reorgs cannot happen on Stellar, the risk model for subscribers is
different from EVM chains. The risks worth guarding against are:

### Risk 1: RPC node lag / staleness

An RPC node can fall behind the canonical chain tip. If your subscriber is
polling a lagging node, `latestLedger` in the RPC response will be behind the
actual network tip. The subscriber may believe it has seen all events up to
ledger N, when in reality the node has not yet ingested ledgers N+1, N+2, etc.

**Detection:** Every `getEvents` response includes `latestLedger`. Compare
this against an expected cadence — if `latestLedger` has not advanced in more
than ~30 seconds (≈ 5–6 ledger close times), the RPC node is likely stalled
or partitioned.

### Risk 2: Subscriber gap (missed ledgers)

If the subscriber process restarts, crashes, or its network connection to the
RPC node breaks, it will miss events emitted in ledgers during the downtime.
This is not a finality issue; the events exist on-chain. The risk is that the
subscriber's own state diverges from on-chain state because it did not consume
the events in the gap.

**Detection and recovery:** Persist the cursor (last seen event ID or ledger
sequence) durably. On restart, re-query from the last checkpoint.

### Risk 3: RPC retention window expiry

Stellar RPC retains events for a default window of **120,960 ledgers
(≈ 7 days)** from the current tip. If a subscriber is offline for more than
this window, the gap cannot be recovered from RPC alone. The events still
exist on the Stellar ledger (the ledger is permanent), but they are no longer
accessible via the standard `getEvents` method against a default-configured
RPC node.

**Detection:** If `startLedger < oldestLedger` in the response, the RPC node
returns an error. This is a hard signal that the gap recovery window has been
exceeded.

**Recovery:** Historical event archives (e.g., [Hubble](https://developers.stellar.org/docs/data/analytics/hubble),
full-history Stellar Core nodes, or third-party indexers) can supply events
outside the RPC retention window. The subscriber must have an out-of-band
recovery procedure documented and tested before going to production.

---

## 4. RPC Subscriber Operational Requirements

This section provides concrete, actionable requirements for any subscriber
polling `synapse-core-contract` events via Stellar RPC.

### 4.1 Normal polling loop

```
Every poll interval (recommended: 1 ledger ≈ 6 s, or at minimum once per minute):

1. Call getEvents with:
   - filters: contractId = <synapse-core-contract-id>, topics = ["synapse", "*"]
   - pagination.cursor = <last_processed_event_id>
     OR startLedger = <last_checkpoint_ledger> if no cursor exists

2. Inspect the response:
   a. Record response.latestLedger and response.latestLedgerCloseTime.
   b. If latestLedger has not advanced since the previous poll AND wall-clock
      time elapsed > 30 s → emit a "RPC node stalled" alert and consider
      switching to a fallback RPC endpoint.

3. Process each event in response.events (ascending id order — this is guaranteed
   by the API):
   a. Deduplicate by event.id (see §4.4).
   b. Dispatch to event handler.
   c. Persist event.id as the new cursor checkpoint (durable write before
      acknowledging the event as processed).

4. Update last_checkpoint_ledger = response.latestLedger for the next poll.
```

**Polling frequency guidance:**

| Use case | Recommended interval |
|---|---|
| Real-time Phase 2/3 trigger (e.g., `done` event starts a swap) | 1 ledger (~6 s) |
| Audit indexer / dashboard | 60 s is fine |
| synapse-web transaction status display | 6–30 s |

Do not poll more frequently than once per ledger — there is nothing new to
observe until the next ledger closes.

### 4.2 Reconnect and gap recovery

When the subscriber restarts or reconnects after any interruption:

```
1. Load last_cursor (event.id) and last_checkpoint_ledger from durable storage.

2. Call getEvents:
   - If last_cursor is set: use pagination.cursor = last_cursor
   - Otherwise: use startLedger = last_checkpoint_ledger

3. If the RPC node returns an error indicating startLedger is older than the
   retention window, follow the out-of-band recovery procedure (§3, Risk 3).

4. Resume the normal polling loop from §4.1.
```

### 4.3 RPC retention window expiry

See §3, Risk 3. Subscribers must detect retention-window errors and have a
documented recovery path before going to production.

### 4.4 Deduplication

Events may be delivered more than once across reconnects or overlapping
polling windows. Deduplicate by `event.id` before dispatching to handlers.

---

## 5. Relationship to Contract Idempotency Guarantees

### Batch-level emission ordering

`process_batch` performs all per-transaction work first. Only after every
transaction in the batch has been processed does the contract call
`emit_batch_processed`, which emits a **single batch-level event** carrying
the batch outcome. Events are therefore **not** emitted one per transaction;
the batch event is the authoritative signal that the batch has completed.

**What a consumer can rely on:**

- The batch event is emitted **only after every transaction in the batch has
  been processed**.
- The batch event **carries the batch outcome** (the result of processing the
  whole batch), not a per-transaction result.
- Per-transaction work happens before the batch event; consumers should treat
  the batch event as the completion marker for the batch.

### Idempotency

Contract operations are idempotent with respect to their inputs. Subscribers
should still deduplicate by `event.id` (§4.4) and persist cursors durably
before acknowledging events as processed.

---

## 6. Operational Checklist

- [ ] Poll at most once per ledger; alert if `latestLedger` stalls > 30 s.
- [ ] Persist cursor (`event.id`) and checkpoint ledger durably.
- [ ] Deduplicate by `event.id` before dispatch.
- [ ] Handle retention-window errors with a documented out-of-band recovery path.
- [ ] Treat the batch event as the completion marker: it is emitted only after
      every transaction in the batch has been processed and carries the batch
      outcome.

---

## 7. References

- [Stellar Consensus Protocol (SCP)](https://developers.stellar.org/docs/learn/fundamentals/stellar-consensus-protocol)
- [Stellar Network Dashboard](https://dashboard.stellar.org/)
- [Hubble](https://developers.stellar.org/docs/data/analytics/hubble)
- [`EVENTS.md`](../EVENTS.md) — event catalogue and semver policy
