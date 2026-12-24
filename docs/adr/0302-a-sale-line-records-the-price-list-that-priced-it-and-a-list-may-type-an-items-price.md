# ADR-0302 — A sale line records the price list that priced it, and a list may type an item's price

**Status** Accepted 2026-12-24 under the owner's approval of the price-list follow-ups ·
**Owner** @maintainers-architecture · **Date** 2026-12-24 · Amends
[ADR-0300](0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
(decision 2's override and checks, decision 6 "no event changes") · Relates to
[ADR-0292](0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md),
[ADR-0024](0024-protocol-version-negotiation.md), [ADR-0248](0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md)

## Context

ADR-0300 is built except its per-item override, so a list's items follow its rule or the channel's
price. The owner approved four follow-ups (2026-12-24): a list may type an item's price; a sale line
records which list priced it; the console warns when a connection names a list the store's menu
does not carry; a list's rule may start from its own channel's price. And one rule: **with no price
list, the base price** — a missing list, entry or rule falls back, never refuses a sale.

## Options considered

| Question | Options | Chosen |
|---|---|---|
| Where a typed list price lives | (a) `price_list_code` on an entry of `prices`, as ADR-0300 worded it; (b) a separate `list_prices` on the placement | (b): every reader of `prices` (bulk editor, item form, quote, export, compiler) takes an entry as a channel price, and one it misread would sell the list price on the channel |
| What records the list | (a) nothing, derive it from the vendor's setting later; (b) `sales.order.opened`; (c) **`sales.order_line.added`** | (c): the vendor's setting changes and the book may lack the list, so only the line knows what priced it |
| Where an unknown code is caught | (a) refuse the publish; (b) **warn and publish** | (b): the owner's fallback makes it safe, and a refusal would block a connection's other settings |

## Decision

1. **A typed list price.** A placement gains `list_prices`, each `sales_channel`, `price_list_code`
   and `unit_price` (integer minor units, zero or more), one per (channel, list), at most 16, in a new
   `jsonb` column; a malformed code, an unknown channel, a duplicate or a negative price is refused
   `422`, and a `PUT` that leaves it out keeps the stored ones. It is ADR-0300 decision 3's override
   and rides the menu chain with its placement. A list is compiled when a rule **or** a list price
   along the chain names it, at most 16 in all.
2. **The fallback, everywhere.** An item's price on a list is its list price, else the list's rule,
   else its price on the channel; an order whose vendor names no list, or a list the book lacks, is
   priced on the channel. None of these is an error at the till, the quote or the preview. What is
   configurable is what ADR-0300 already makes optional: the connection's list, a list's rule, a
   list price. No new setting.
3. **A list's rule may start from its own channel.** For a list rule only, `base_sales_channel` may
   equal `sales_channel` ("APP_A = Delivery + 2 %"): the base is the item's **typed** price on the
   channel, so it is refused `422` while a channel rule on the menu derives that channel, and a
   channel rule may not then derive it (depth one, as before).
4. **The line records its list.** `sales.order_line.added` gains `price_list_code`, set when the
   line was priced from a list's catalog (the vendor names the list and the book carries it), absent
   otherwise, on older lines, and off the wire while absent. A later price override keeps it. Schema
   version 1 and `PROTOCOL_VERSION` stay: the field is additive (ADR-0024). It names a price list,
   never a person.
5. **An unknown list is warned about.** `PUT /admin/config/integrations` publishes as before and
   answers `unknown_price_lists`: each (`connection_id`, `price_list_code`) whose code the store's
   published menu does not carry. The console shows them after a publish, saying those orders are
   priced at the channel's prices.

## Consequences accepted

- One migration (`catalog_placements.list_prices`), additive event, route and response fields; no
  port or protocol-version change. ADR-0300 decision 6 no longer holds: one event field changes.
- Reports and projections do not read the new field yet; it is there for audit and later analysis.
- A menu publish that drops a list a connection names is not warned about; the integrations publish is.
