# ADR-0292 — A channel's prices derive from one base, and every order prices through one engine

**Status** Accepted 2026-12-23 under the owner's approval (Phase 11, owner question 5.3) · **Owner** @maintainers-architecture ·
**Date** 2026-12-23 · Extends [ADR-0066](0066-cloud-catalog.md) (entity 9, price lists, and the
day-part scope, neither built) · Restates [ADR-0219](0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md),
[ADR-0222](0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md) decision 4,
[ADR-0248](0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md) decision 1 and
[ADR-0290](0290-the-edge-prices-a-tables-line-as-it-prices-every-other.md) as one rule ·
Relates to [ADR-0291](0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)

## Context

What is built (audit, `GAPS-AX.md`):

- **Per store:** yes, by menu inheritance. A store menu names a parent (brand, tenant); a placement
  on the child replaces the parent's placement for that item; publish compiles one menu for one store.
- **Per channel:** yes, but **every price is typed**. A placement lists one price per channel
  (`DINE_IN`, `TAKEAWAY`, `DELIVERY`, `QR`, `KIOSK`, …); a channel with no price does not sell the
  item. Opening a channel means typing every price again. ADR-0066's price list entity was never built.
- **Per vendor** (Grab ≠ ShopeeFood): no. Both are `DELIVERY`; ADR-0248 can sell at the app's price.
- **Per day-part:** no. ADR-0066 names it as a scope; nothing resolves it.
- **Pricing paths:** the table, counter, QR, marketplace and `/v1/orders` lines all call
  `pos_core::menu::reprice_line`, but only the table and counter paths check modifier rules, and the
  exceptions that let a client's price stand are spread over four records.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| 1. Keep typed prices per channel | No work | A new channel or a price rise is hundreds of edits; channels drift |
| 2. A full price-list entity, items × lists | ADR-0066's model | A second place a price lives; the console needs a grid editor first |
| 3. **A derivation rule per (menu, channel)**: base channel + amount or percent + rounding step; a typed placement price overrides it | One base price per item; a channel is one row; per-store via the menu chain as today | A typed price must be visibly marked "override" or people forget it |
| 4. Per-vendor catalogs in `MenuBook` | Grab and ShopeeFood can differ | A wire key change; not needed while one delivery price serves both |

Option 3 is chosen; option 4 is a later decision when a tenant needs it.

## Decision

1. **Derivation rule** (new `catalog_menu_price_rules`): `menu_id`, `sales_channel`,
   `base_sales_channel`, `adjust_mode` (`PRICE_ADJUST_MODE_UNSPECIFIED` read as `NONE`, `NONE`,
   `PLUS_AMOUNT`, `PLUS_PERCENT`), `amount` (minor units, may be negative), `bps`, `rounding_step`
   (minor units, 0 = none, e.g. 1 000 VND). The base channel's price must be typed (depth 1); a rule
   on its own base or on a derived base is refused `422`.
2. **Compile.** For each placement and channel: a typed price wins (the per-item override); else the
   most specific rule along the menu chain derives it from the typed base price: base + `amount`, or
   base + base × `bps` / 10 000 rounded half-up to the minor unit; then half-up to `rounding_step`.
   No typed base, no price: the item is not sold on that channel, as today. Integer only.
3. **Availability windows.** A placement gains `availability`, a list of `PublishedSchedule` (ISO 8601
   weekday mask, Monday = bit 0; local minutes; the store's IANA zone), compiled to
   `MenuEntry.availability` (additive; empty = always). The console takes `HH:MM`. The edge reads the
   minute through `ClockSource` and refuses a line outside every window as it refuses an 86'd item.
4. **One pricing engine for every way in.** Till, table, counter, QR, kiosk, `/v1/orders`, delivery
   connectors and the console's previews all price and check a line with the one `pos-core`
   function (with ADR-0291's options) on the compiled book. A price a client sends is **ignored**,
   with exactly two exceptions:
   - an item with `open_price`: the typed price within its bounds (ADR-0222); a lower price than the
     catalog's needs `billing.price.override` with a reason and an approver (ADR-0219);
   - a vendor connection whose `price_source` is `APP`: the app's unit price, flagged beyond its
     tolerance (ADR-0248).
   Nothing else may let a client's price stand. A cloud-side quote is advisory and calls the same
   function; the edge's priced line is the record. A shared contract test feeds the same cases to the
   edge routes and to the cloud quote.

## Consequences accepted

- One migration (rules) and one wire field (`availability`), additive; the publish gate of ADR-0291
  decision 12 covers the field.
- A typed price that equals what the rule would derive is kept as typed; the console offers to clear
  it so it follows the rule again.
- Rounding to a step can move a derived price by up to half a step, which is the point of the step.
- Per-vendor prices and day-part menu switching stay open (option 4; windows cover "breakfast items").
