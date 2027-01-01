# ADR-0363 — Events reach the cloud over HTTPS only, and a cell runs no bus

**Status** Accepted 2026-12-31 (owner's decision) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Supersedes
[ADR-0089](0089-edge-event-bus-transport.md),
[ADR-0310](0310-the-event-bus-port-opens-only-when-the-deployer-opts-in.md) and the bus clause of
[ADR-0276](0276-pos-cloud-encrypts-at-rest-its-backups-before-they-leave-and-its-bus-always.md) · Built
only after [ADR-0376](0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md) ·
Amends
[ADR-0143](0143-the-device-credential-syncs-and-events-travel-over-https.md), which keeps NATS as an
option

## Context

An activated store sends its events over HTTPS with its own credential (ADR-0143). A new cell keeps the
bus closed and `[nats]` commented out (ADR-0310), so by default the cell runs a broker that no store
reaches and the cloud does not read. Where a deployer opts in, the bus carries two things:

- **Events**, on one stream that every store shares. The cloud's cursor hands each pull to one append,
  and an append takes one store's events, so a pull that mixes two stores is refused and sent again.
  This path would need work before a fleet could use it. No test covers it with two stores.
- **The configuration wake** (ADR-0195), which lets a store pull a change at once instead of at its next
  30 s poll. ADR-0376 moves it to the request each store already holds open, with the same one-second target.

HTTPS already covers the fleets in [`capacity-and-reliability.md`](../capacity-and-reliability.md):

| | The largest scenario (1,000 stores, 500 bills a day) | HTTPS today |
|---|---|---|
| Events at peak | 222/s, bursts of 500–700 | about 34,000/s into PostgreSQL on 4 vCPU, measured; 3,500/s paced at 32 ms p99 |
| Batches | at most 200 requests a second: each store sends every 5 s, and only when it sold | one bounded batch, 256 events or 4 MiB, in one transaction |
| A store offline for a day | about 4,000 events | 16 batches; the default limit allows 600 requests a minute |

The ingest figures are of the append itself, not of the HTTP front before it; the target machine's own
figure is still the pilot's to measure.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep both, and repair the cursor | Two meanings of "synced" (ADR-0143), one token shared by the whole fleet, a second ingest to keep correct, a fourth container, and a dependency tree with two exceptions of its own in `deny.toml`, one a security advisory, for a path no default cell uses |
| B | Keep the bus for the wake alone | The broker, its port, token and TLS all stay, for a wake that ADR-0376 carries without it |
| C | **Remove the bus** | It must wait for ADR-0376, or a changed setting would take up to 30 s to reach a store |

**C.**

## Decision

1. **Nothing is removed before the wake has moved.** The first pull request of this record waits until
   ADR-0376's code is merged and its latency test passes without a broker.
2. **One way in.** A store publishes through `cloud-sync-http`. The cloud's cursor, its stream probe and
   the alert on the stream's fill, and `[nats]` in both configurations are removed.
3. **No broker in the cell.** The container, its volume and token, `NATS_PUBLIC` and port 4222 leave
   `deploy/` and `k8s/`. `link-nats`, `async-nats` and the two `deny.toml` exceptions only they need go.
4. **The ports stay.** `MessageLink` keeps its HTTPS adapter, its fake and its contract suite, and
   `StoreWake` keeps the adapter ADR-0376 gives it.
5. **A configuration that still names the bus is refused at start**, on the store and on the cloud, with
   a message that names this record. It is never ignored in silence.

## Configuration

None added. `[nats]`, `POS_EDGE_NATS_URL` and `NATS_PUBLIC` are removed.

## What is lost, and how it could come back

- **A buffer in the cloud while PostgreSQL is down.** Each store's outbox already holds what was not
  taken, and selling never waits for it.
- **Fan-out to other readers of the stream.** There are none.
- **A wake that crosses nodes.** A cell of several nodes has no wake between nodes for orders or
  configuration until the record ADR-0376 leaves for later.
- **Coming back** is one adapter behind `MessageLink` that passes its contract suite, the consumer, the
  two start-ups, the deploy files and a dependency review: about 1,100 lines and 600 of tests today, and
  still in the history. No event, schema or published route changes in either direction. The sign that it
  is needed would be HTTPS ingest measured near its ceiling.

## Consequences accepted

- "Synced" means one thing: the cloud has the event in its log.
- A cell listens on 80 and 443 only, one fleet-wide secret is gone, and 256 MB of its memory is free.
- The gates for opening the bus (H12, P1) and the risks and keys recorded for it are closed in the same
  pull requests that remove it.
- The removal changes the workflows that start a broker for their tests. Those files are the owner's to
  change, so that part is a pull request of its own.

## Amendment 1 — 2027-01-01: what stayed when the bus was removed

- **One of the two `deny.toml` exceptions stays** (decision 3). RUSTSEC-2026-0620 reaches the tree through
  `updater-minisign` as well, by the same `ed25519-dalek`. The other skipped the whole subtree of `async-nats`, and
  hid five doubled crates that other dependencies bring too; each now has a skip of its own, with its reason.
- **Three empty names stay until the workflows change**: the package `link-nats` in `tools/workflow-names`, the test
  file `crates/pos-cloud/tests/cursor.rs`, and a compose service `nats` that is never started and is no broker. The
  workflows still call them by name and would fail without them.
