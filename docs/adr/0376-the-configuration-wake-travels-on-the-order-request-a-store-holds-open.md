# ADR-0376 — The configuration wake travels on the order request a store holds open

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Supersedes
decisions 1, 3 and 5 of [ADR-0195](0195-the-cloud-wakes-a-store-to-pull-its-config.md) (the wake's
transport, adapter and credential); its decisions 2, 4 and 6 stand · Extends
[ADR-0062](0062-the-relay-wake.md) · Comes before
[ADR-0363](0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md)

## Context

ADR-0195 sets a target: a published change runs on a store within one second, p95. Today only a store on
the bus meets it (118 ms, p95). A default cell keeps the bus closed (ADR-0310), so its stores wait for the
30 s poll. Every activated store already holds one request open to the cloud, all day:
`GET /sync/stores/{store_id}/orders`, held for up to 20 s and asked again at once (ADR-0062).

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the bus for the wake | A broker, a port and a token shared by the fleet, for one signal |
| B | Hold a second request open, on the configuration route | Twice the held connections; ADR-0195 option 2 refused it for that |
| C | Poll every second | 1,000 requests a second at 1,000 stores, nearly all answered *nothing new* |
| D | **Answer the held order request early when the configuration changed** | The order route learns one thing about configuration |

**D.** It is not the live link ADR-0062 refused: the store still asks, no order or configuration
travels a new way, and the wake only triggers the pull.

## Decision

1. **The store says which version it was last told of; the cloud answers when there is another.** The
   request gains an optional query parameter, `told_config_version_id`, empty when the store was told of
   none. When the store's newest version differs, the cloud answers at once with its pending orders, or
   none, and every answer to such a request names the newest version in the response header
   `pos-config-version-id`, so a store can tell a cloud that says nothing from one with nothing new. The
   body does not change.
   A request without the parameter behaves as today, so either side may be one release older.
   The cloud holds the request and answers a configuration change whether or not the store takes orders
   through the relay.
2. **Told, not applied.** A store that cannot apply a version is told of it once and keeps its last good
   one; the 30 s poll tries again. Naming the applied version instead would answer it in a loop.
3. **Between two requests nothing is lost.** The cloud compares versions as each request opens, after it
   subscribes and before it waits. A change made while no request was held is answered by the next one:
   at once in the ordinary case, after the orders in hand when a batch has just arrived, and after the 5 s
   back-off (2.5 to 7.5 s, with jitter) when the connection had failed. The poll runs beside all of these.
4. **The wake stays inside one node.** The save raises the in-process wake on its own node. A request held
   on another node finds the change at its fallback read, which reads the version beside the queue every
   5 s, as it finds an order (ADR-0309). A wake between nodes, for orders and configuration together, is
   a later record.
5. **At most one wake a second for a store, on each node.** Changes closer together are told as one, the
   newest. A store that keeps naming an old version therefore gets one early answer a second: 60 requests a
   minute, where the `/sync` limit allows a client 600. An order is never held back by this.
   A publish to 1,000 stores costs one early answer, one pull and one reopened request each. A store
   waits a random time up to 300 ms before its pull, so that they do not all arrive together.
6. **The port stays.** `StoreWake` gets this adapter, in the store's relay client, and it passes the
   contract suite `link-nats` passes: *connected* is the first answer, and the first after a failure. A
   store listens this way whether or not it has a bus, and the bus's wake is no longer sent.
7. **The credential does not change.** The request already carries the box's own, which reaches only its
   own store. A key without `relay_orders` gets no wake and keeps the poll.

## The target, and what measures it

The same as ADR-0195 decision 6. A store still reports, in its heartbeat, whether it hears wakes and its
wake-to-apply times. The post-merge test (`dashboard/tests/publish-to-edge.mjs`) keeps its clock, its
rounds and its one-second budget, from the console's write to the store running the version, and fails if
a version arrives by any path but the wake. It needs no broker, and the time it measures includes
the random wait. The job may go on starting its broker, unused, so this record needs no workflow change.

## Configuration

None. The one second, the 300 ms, the 20 s hold and the 5 s fallback are constants.

## Consequences accepted

- Every cell of one node meets the one-second target. On a cell of several, a store held by another node
  is told within 5 s.
- Held requests read one more indexed row every 5 s: about 200 reads a second at 1,000 stores.
- A store whose order request is failing also loses its wake, and keeps the poll. The relay's failure is
  already in its log.
- No event, permission, scope or protocol version changes; the query parameter and header are additive.
