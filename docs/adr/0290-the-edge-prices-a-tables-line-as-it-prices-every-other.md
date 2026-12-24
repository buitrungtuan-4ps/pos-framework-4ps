# ADR-0290 — The edge prices a table's line as it prices every other

**Status** Accepted 2026-12-23 under the owner's approval of Phase 11, on a human reviewer's
approval of the pull request that records it, because it closes a way around
`billing.price.override` (proposed 2026-12-22, Phase 10, end-to-end demo finding; built in #1604) ·
**Owner** @maintainers-architecture
· **Date** 2026-12-22 · Amends [ADR-0222](0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
decision 4 ("every other item keeps the table path's device-copied price") · Enforces
[ADR-0219](0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md) and ADR-0222's
fixed rule "the edge prices every line" · Relates to [ADR-0146](0146-a-counter-store-starts-its-own-orders.md),
[ADR-0196](0196-every-act-paints-first-and-money-waits-for-the-edge.md)

## Context

`POST /api/tables/{id}/lines` takes the line as the till captured it: `unit_price`, `line_total`,
`tax_class_id` and `tax_rate` come from the device, and the edge records them in
`sales.order_line.added`. Only an open-price item is priced by the edge (ADR-0222 decision 4). Every
other path prices for itself: a counter or tab line (`POST /api/orders/{id}/lines`, ADR-0146), a
cloud, QR or delivery order (the intake), and a price change after the fact (`sales.order_line.repriced`,
which needs `billing.price.override`, a reason and an approver, ADR-0219).

On the Phase 10 demo, with fake data, a paired device holding only `sales.line.add` put a
150,000 ₫ pizza on a table for 1 ₫ at a 0 % tax rate. The bill, the receipt, the e-invoice and the
cloud's reports all carried it. So the table path is a way around ADR-0219's approver and around
the published tax table. A till with a stale menu (a price published less than one poll ago) also
records the old price, while a counter line on the same store records the new one.

## Options considered

1. **The edge prices the line and ignores the device's amounts** (chosen). The edge runs
   `pos_core::menu::reprice_line` on the line, as the counter path already does. It uses the
   session's book and channel, and the typed price for an open-price item, as today.
   - Pros: one rule for every path, so there is nothing to bypass. No wire change: the fields stay
     accepted, so older tills keep working. A stale till sells at the current price. The cost is a
     few in-memory lookups (the counter path's cost today).
   - Cons: for up to one config poll after a price change, the till's optimistic line can differ
     from what the edge records until the till re-reads the order. ADR-0196 already accepts that:
     money waits for the edge.
2. **Refuse a line whose amounts differ** (`409`, the till re-reads the menu).
   - Pros: the cashier sees a price change at once.
   - Cons: every line on a till with a stale menu fails until its next pull, so selling stops for
     up to 30 s after each price publish. It needs a new refusal, till handling and strings in three
     languages.
3. **Accept a different price only as an override**, with `billing.price.override`, a reason and an
   approver on the add.
   - Pros: an override in one tap.
   - Cons: it duplicates `POST /api/lines/{id}/price`, which already does this with its bounds. It
     grows the request body. It keeps two places where a price can be changed.
4. **Keep the device's price and flag differences for the console.**
   - Pros: no behaviour change at the till.
   - Cons: the money is already wrong when the flag is read, and the e-invoice has been issued. It
     detects the problem and prevents nothing.

## Decision

1. **The edge prices every table line.** `unit_price`, `line_total`, `display_name`, `tax_class_id`
   and `tax_rate` come from `reprice_line` over the session's menu, tax table and channel. The
   device's copies of them are ignored. An open-price item keeps ADR-0222 decision 4: the typed
   price is the device's unit price less its modifiers', and it must be within the item's bounds.
2. **A different price needs the override.** Changing a line's price stays
   `POST /api/lines/{id}/price` (`billing.price.override`, reason, approver, ADR-0219).
3. **No wire change.** The request keeps its fields, and they stay required, so the route schema
   and the protocol version are unchanged. The route's documentation says which fields the edge
   reads. Making them optional would be an additive change, and it waits until a till needs it.
4. **Refusals are the counter path's.** An unknown or unavailable item or modifier is refused as
   `ITEM_NOT_SELLABLE`, and a class with no tax rate on the channel as `TAX_RATE_NOT_CONFIGURED`.
   Before this change, such a line was recorded at whatever the device sent.
5. **Lines already recorded are left as they are.** Events are the record (AGENTS.md §1 rule 4), and
   a bill covers the lines it was opened over (ADR-0128). A table open when the store updates keeps
   the amounts of the lines it already holds. Its bill, receipt and e-invoice add up as before.
   Every line added after the update is priced by the edge. No migration, replay or re-fold runs.
   Nothing marks a line recorded before the change. An operator who suspects a bill compares its
   lines with the menu of that day.

6. **A store that has synced no menu records the line as sent.** With an empty menu, the edge has
   nothing to price from, and the till, which reads the same menu, shows nothing to sell. The line
   is recorded as before this change, as `check_modifiers` already does for an item with no groups.
   - Pros: an unsynced or test store behaves as today, and about 140 existing tests that sell on a
     bare session keep their meaning unchanged.
   - Cons: a device can still set its own price on a store whose menu node never arrived. That store
     cannot sign anyone in either (no roster), so the exposure is a box that is not trading. The
     alternative, refusing every line, is stricter, and it would turn a sync fault into "nothing can
     be sold".

## Consequences

- An approver is needed for every price below the menu's, on every path.
- The till's tap gate (ADR-0208) is unchanged. The edge does one more catalogue walk per line,
  in memory, as the counter path already does, and the till's optimistic paint does not wait for
  it.
- A till that showed a price published less than a poll ago is corrected by the edge. The guest
  pays the current price, as on the counter.
- The few tests that sold a table line at a price, a modifier or a channel the session's menu did not
  have now put that item or rate on their menu. That is the behaviour being fixed, not a loosened
  test.
