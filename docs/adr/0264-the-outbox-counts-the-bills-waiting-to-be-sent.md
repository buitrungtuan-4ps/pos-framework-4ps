# ADR-0264 — The outbox counts the bills waiting to be sent

**Status** Accepted 2026-12-08 under the owner's approval of UX Phase 3 · **Owner** @maintainers-architecture · **Date** 2026-12-08 · UX Phase 3
("Máy bán hàng theo vai trò") · Amends the `EventStore` port of
[ADR-0026](0026-port-shapes.md) · Relates to
[ADR-0137](0137-a-deep-outbox-warns-and-never-refuses.md)

## Context

The till's status bar says "N thay đổi chờ gửi" from `GET /api/sync`'s `outbox_depth`
(ADR-0137). That number counts events: one table of three guests is a dozen of them, so the
figure jumps by ten for each sale and means nothing to a cashier. The store review (ux-store finding
19) asks for the count staff actually care about: "N hóa đơn chờ gửi", the bills taken here that
the central server has not received yet.

The till cannot count them itself. The only read of the outbox is `EventStore::outbox_depth`, which
counts every event; `outbox_batch` would mean paging through up to the planned depth of 100,000
rows on every status poll.

## Options considered

1. **Count in the edge's memory**, bumping on each settle and dropping on each acknowledgement. No
   port change, but the number is wrong after a restart until it is rebuilt from the outbox, which
   needs the read this ADR adds anyway.
2. **Page `outbox_batch` and filter.** No port change; unbounded work per poll on a deep outbox.
3. **A counting read on the port, by event type** (chosen).

## Decision

1. **The port.** `EventStore` gains one required method:

   ```rust
   /// How many events of `event_type` are waiting in the outbox.
   fn outbox_depth_of(&self, store_id: StoreId, event_type: EventType)
       -> impl Future<Output = Result<u64, PortError>> + Send;
   ```

   It is exact for what is in the outbox at the moment of the read, and it never exceeds
   `outbox_depth`. It reads; it changes nothing.
2. **A bill is a settled bill.** The edge counts `billing.bill.settled`. A bill voided after it was
   paid is still the same bill. A bill that is still open has nothing to send yet.
3. **The adapters.** Every `EventStore` adapter implements it and passes a new case in the shared
   contract suite (`pos-contract-tests`): the count rises with an append of that type, ignores other
   types and other stores, and falls with `acknowledge_outbox`.
   - `store-sqlite` adds a nullable `event_type` column to `outbox` through an additive migration.
     The column is written on insert and backfilled from the envelope by the migration, with an
     index on `(store_id, event_type)`. The count is then an index range, never a JSON scan, at
     any depth.
   - `store-postgres` and `pos-fakes` count by the envelope's `event_type` in whatever way stays
     bounded.
4. **The route.** `GET /api/sync` gains `outbox_bills: u64`, the count from decision 2. The field is
   additive; `outbox_depth` stays as it is and still drives the levels and the alert (ADR-0137).
5. **The till.** The status bar reads "N hóa đơn chờ gửi" when `outbox_bills` is above zero. When
   it is zero but events are waiting, the bar reads "Đang gửi…" with no number. Staff never see an
   event count. The Devices screen keeps the event depth for a technician.

## Consequences accepted

- A port change: every out-of-tree `EventStore` adapter must add the method. There are none today.
- One additive `store-sqlite` migration. It backfills the outbox in one statement at upgrade, so an
  upgrade on a store with a deep outbox takes longer.
- No event, `pos-proto` or permission change. The API snapshot changes through its generator.
