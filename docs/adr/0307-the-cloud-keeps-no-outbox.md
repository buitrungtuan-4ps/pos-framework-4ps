# ADR-0307 — The cloud keeps no outbox

**Status** Accepted 2026-12-25 under the owner's decision 4 ("check who reads it; nobody → stop
writing (A); someone → read the events table by position instead (C)") · **Owner**
@maintainers-cloud · **Date** 2026-12-25 · Amends [ADR-0026](0026-port-shapes.md) §3 and §4 (who
keeps an outbox) · Relates to
[ADR-0131](0131-a-chained-event-log.md), [ADR-0264](0264-the-outbox-counts-the-bills-waiting-to-be-sent.md)

## Context

`EventStore::append` writes each event and its outbox row in one transaction. The outbox exists for
one reason: publishing to another system cannot share the transaction, so an event waits in the
outbox until it has been sent, and is acknowledged after (ADR-0026 §4).

At a store, `pos-edge`'s publisher reads the outbox, sends it to the cloud and acknowledges it. In the
cloud, `store-postgres` writes the same rows into `event_outbox` for every ingested event. The trace
for this record found **no reader**:

- No production code in `pos-cloud` or any `pos-cloud-*` crate calls `outbox_batch`,
  `acknowledge_outbox`, `outbox_depth` or `outbox_depth_of` on the cloud store. The only callers are
  `pos-edge`, `pos-edge-app`, the shared contract suite and the adapters' own tests.
- The cloud's `outbox_depth` fields (heartbeat, fleet view, lease handover) are the number a
  **store** reports about its own outbox, stored in `store_liveness`. They never read `event_outbox`.
- The cloud's outbound paths read the log itself: webhooks by a cursor over `events` (P7), the
  rollup projector and the e-invoice feed by their own cursors. `link-nats` and `cloud-sync-http`
  are the edge's uplinks.
- Migration `0001` already says so: "nothing drains this in the cloud today". The doc comment in
  `outbox_count.rs` ("drained continuously") was wrong.

Measured on PostgreSQL 16 over 575k rows (round-2 capacity work): an `event_outbox` row with its
index costs **988 bytes** beside 1,152 for the `events` row, about 46% of event disk and WAL. At the
1,000-store target (30 M events a day) that is about 30 GB a day, kept forever, because nothing
deletes it.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. **Stop writing it in the cloud.** The PostgreSQL adapter keeps no outbox; its outbox reads answer empty. | Removes ~46% of event disk and WAL and one insert per event. No new table, column or job. | The adapter no longer meets the outbox cases of the shared suite as written, so the suite must say which stores keep one. |
| B. Keep writing it and add a drain or a retention sweep. | No contract change. | Pays the write, the WAL and a delete for rows nobody reads. |
| C. Read the `events` table by position instead. | Keeps the outbox calls working over the log. | Needs a commit-order position on a multi-terabyte partitioned table. An identity column is assigned at insert, not at commit, which is exactly the lost-write hazard ADR-0026 §3 rejects. It also needs a per-store acknowledgement cursor, for a reader that does not exist. |

The owner's rule picks between A and C by whether anyone reads it. Nobody does, so **A**.

## Decision

1. **Only a store that publishes onward keeps an outbox.** The edge does, and nothing about it
   changes. The cloud is where events end up, so it keeps none: `store-postgres` stops writing
   `event_outbox` in `append`.
2. **An `EventStore` that keeps no outbox answers its outbox calls as empty.** `outbox_batch`
   returns no records, `acknowledge_outbox` removes nothing (`0`), and `outbox_depth` and
   `outbox_depth_of` are `0`. That is the truth for such a store: nothing is waiting to be sent
   anywhere. The trait's signatures do not change. Only its documentation says which stores keep an
   outbox.
3. **The shared suite holds each store to a declaration.** `EventStoreHarness` gains
   `keeps_outbox()`. It is required, with no default, like `chains()` (ADR-0131 decision 5). The
   declaration is checked both ways. A harness that says `true` runs the outbox cases as they are.
   One that says `false` must show an empty outbox after committed appends, and fails if its store
   hands out any record. `store-sqlite` and the in-memory fake answer `true`, and `store-postgres`
   answers `false`.
4. **Nothing is dropped.** The `event_outbox` table, its index and migration `0001` stay as they
   are; migrations are not edited once released, so its comment ("present for EventStore port
   conformance") is superseded by this record rather than rewritten. A cloud that upgrades still holds the rows written before this change, and nothing reads
   them. The upgrade note says that an operator may run `TRUNCATE event_outbox` to reclaim the space.
   It is safe because nothing reads the table. It is not automatic, because deleting data is the
   operator's call.

## Consequences accepted

- About 46% less event disk and WAL in the cloud, and one fewer insert per event.
- If the cloud ever relays events onward through an outbox, that needs a new record. It would bring
  a commit-order position (option C done properly), not this table.
- `outbox_depth` in the cloud's own logs and views keeps meaning the store's reported backlog.
- No wire, `pos-proto`, protocol-version, permission or migration change.
