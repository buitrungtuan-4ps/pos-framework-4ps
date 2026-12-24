# ADR-0261 — Reports group by base kind, and the product mix shows ordered and sold

**Status** Accepted 2026-12-01 under the owner's decisions · **Owner** @maintainers-architecture ·
**Date** 2026-12-01 · Phase 11 · Amends [ADR-0260](0260-order-types-and-sale-sources-are-published-lists.md)
decision 6 (its "to confirm" on grouping by base kind) · Details
[ADR-0081](0081-reports-and-analytics.md) decision 3

## Context

The owner, 2026-12-01: (1) group the reports by base kind, so "Mang về (gộp)" sums Mang về, Tự đến
lấy and Mua qua xe, on the till's X screen, the printed X and the console's X/Z; (2) the console's
product mix, today counted as ordered (voided bills included), shows "Đã gọi" (ordered) and "Đã bán"
(sold, without the items of voided bills, so it agrees with revenue) side by side: option C,
additive. HQ can change a published type's base kind (ADR-0260 refuses only a dropped token). A bill
voided **before** payment leaves its lines on the order, to be billed again.

## Options considered

1. **Base kind from today's `order_channels` list, when the report is served.** A base kind edited
   later would move old days, and the till and the console could read two versions. Refused.
2. **Base kind as the order recorded it** (chosen): the `SalesChannel` the type's base set when it
   opened (ADR-0260 decision 4), read by the derivation both sides already call. No event change.
3. **Sold = ordered less a voided bill's items at the void.** Takes out the lines of a bill voided
   before payment that are then billed again and sold. Refused.
4. **Sold = the lines on each bill that settled, taken back when voided after payment** (chosen).

## Decision

1. `pos_proto::sale_channel::SaleChannel` gains `base_order_type`: `ORDER_TYPE_DINE_IN`, `_TAKEAWAY`
   or `_DELIVERY`, or `ORDER_TYPE_UNSPECIFIED` where the order's type is not recorded, from
   `derived_order_type(channel, table)`. It is part of a line's key: a type whose base HQ changed
   reads as one line per base.
2. Every channel · type line carries it: the console's `by_channel[].base_order_type` and the till's
   X `channels[].base_order_type`. The till's X screen, the printed X and the console's X/Z add a
   third grouping after "by channel" and "by type": by base kind, each labelled with the built-in's
   name and "(gộp)" / "(all)". Each group is the sum of its lines, so the groups sum to the bills and
   sales beside them; a void after payment leaves its line as today (ADR-0258, ADR-0259). A console
   day stored before this field groups a built-in type under itself and a custom one as not
   recorded, until the rollup is reset.
3. `ItemMix` keeps `ordered_qty_milli` and `ordered_value` ("Đã gọi", unchanged) and gains
   `sold_qty_milli` and `sold_value` ("Đã bán"): each line on a bill settled that day, at the
   quantity and total it last had, counted on the settle's day as revenue is; a void after payment
   takes them back from that day. Items on a bill voided before payment, and a line voided alone,
   are on no settled bill. So where the rollup saw every line, a day's `sold_value` sums to its
   `gross`. The console's product mix shows both columns. The revenue route and the X/Z carry both;
   the CSV export carries no mix today and is unchanged.

## Consequences accepted

- A pos-proto change without a wire change: `SaleChannel` is not an event or a route body.
- Bills, lines and settled bills are kept for "sold" in the rollup's blob, bounded as ADR-0259's
  channels are; a line added before the rollup kept lines sells nothing until a reset.
- The till has no product mix; a live run checks "sold" against the till's own bills.
