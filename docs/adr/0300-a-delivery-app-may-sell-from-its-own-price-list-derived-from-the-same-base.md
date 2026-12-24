# ADR-0300 — A delivery app may sell from its own price list, derived from the same base

**Status** Accepted 2026-12-24 under the owner's decision (option 2b) · **Owner** @maintainers-architecture ·
**Date** 2026-12-24 · Extends [ADR-0292](0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
(its option 4, per-vendor prices) · Relates to [ADR-0215](0215-a-delivery-order-names-its-vendor.md),
[ADR-0248](0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md),
[ADR-0259](0259-a-sale-is-reported-by-its-channel-and-its-order-type.md),
[ADR-0291](0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md) decision 12

## Context

The owner decided (2026-12-24) that delivery apps may sell at different prices to offset their
different commissions, e.g. one app at base + 20 % and another at base + 18 %. Today both are
`SALES_CHANNEL_DELIVERY` with one price. A delivery order names its vendor by `vendor_id`, the
tenant's delivery connection id, which is **scoped to one store** (ADR-0215 decision 1); the store
sees only that opaque id (decision 6). The edge prices the order from the book's delivery catalog,
then applies the connection's `price_source` (ADR-0248 decision 1).

## Options considered

| Option | Pros | Cons |
|---|---|---|
| (a) A price per `vendor_id` under delivery | No new name | A connection is per store, so a brand's "app +20 %" is one rule per store; a replaced connection loses its prices |
| (b) A sales channel per app | Channel rules work unchanged | Names vendors in `pos-proto` (against ADR-0215 decision 6); a protocol change and a store release per new app; splits tax rows, fees, reports and windows keyed by channel |
| (c) **A named price list under a channel**: rules and per-item overrides target (channel, list); each delivery connection names its list | One base and ADR-0292's rule and engine, unchanged; brand-wide through the menu chain; connections share a list; the vendor stays opaque; a new app is one connection setting | A code typed in two places; a book carries one more catalog per list |

Option (c) is chosen: the most additive, and the only one that keeps one rule and one engine.

## Decision

1. **A price list is a code** (`PriceListCode`): 1–32 of `A–Z`, `0–9`, `_`, starting with a letter
   (`GRAB_FOOD`, `SHOPEE_FOOD`), the tenant's choice. No entity table: a list exists where a rule,
   an override or a connection names it.
2. **Rules and overrides.** An ADR-0292 rule gains an optional `price_list_code`; its key becomes
   (menu, channel, list), with the same fields, depth-one typed base and checks. A placement price
   gains an optional `price_list_code`: a typed price for (channel, list) is the per-item override.
3. **Compile and fallback.** For each (channel, list) a rule or override along the menu chain names,
   the compiler emits a catalog in which an item's price is its typed override; else the list's most
   specific rule applied to the typed base with `derive_channel_price`; else **the item's price on
   the channel, as today**. An item not sold on the channel is not sold on its list. Options,
   groups, courses and windows compile as for the channel. `pos_core::menu::price_on_list` holds
   this order. The book gains `price_lists` (`sales_channel`, `price_list_code`, `catalog`),
   additive, omitted while empty, at most 16.
4. **How an order picks its list.** A delivery connection's optional setting `price_list` rides the
   store's `vendors` node as `price_list_code`. The edge prices every line of that vendor's order,
   inbound or added at the till, from `MenuBook::catalog_for_price_list`, which falls back to the
   channel's catalog when the vendor names no list or the book has none. ADR-0248 applies on top:
   under `APP` the app's price stands and the list price is what its tolerance compares; under
   `MENU` the list price is charged. Nothing else picks a list.
5. **Cloud.** The quote and the drafts preview take an optional `price_list_code` and price through
   the same compile and `reprice_line`; the shared pricing table gains list cases fed to both
   sides. The console's Channel prices tab lists and writes a list's rules beside the channel's.
6. **Reporting** is unchanged: delivery sales are already split and reconciled by vendor (ADR-0259,
   ADR-0248) and a line records the price it sold at. No event changes.
7. **Release gate.** `price_lists` joins the option-link keys: a menu carrying one is published
   only to a store that has reported 0.15.0 or later (ADR-0291 decision 12), since an older edge
   would charge the delivery price. The vendors node's field is ignored by an older edge.
8. **Permissions are reused**: rules under `console.catalog.manage` (read `console.data.read`),
   overrides as placements, the connection setting under `console.integrations.manage`, the quotes
   under `console.reports.revenue`. No new permission.

## Consequences accepted

- One migration (a rule's key gains the list) and additive wire fields; no port, event or
  protocol-version change.
- A mistyped code falls back to the channel price without error; the console offers the codes in use.
- A book grows by one catalog per list a store's menu chain names.
- Day-part menu switching stays open.
