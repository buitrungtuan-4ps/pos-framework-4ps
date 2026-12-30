# ADR-0366 — Campaigns are not offered until a till applies them

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0077](0077-campaigns-and-scheduling.md) (decisions 1 to 4: what may be published and minted before the
sale applies it) · Relates to [ADR-0291](0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md),
[ADR-0302](0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md),
[ADR-0325](0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md),
[ADR-0344](0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)

## Context

HQ can author a campaign, publish it to a store, schedule it and mint voucher codes for it. The store reads
the node and nothing prices with it: ADR-0077 deferred the sale side. A chain that sets up a happy hour is
told it is live, and every guest pays full price.

Applying it is more than a call to the engine. As authored, a campaign cannot say what it is about: an
item-level one names no item or category, and a combo one no items and no set price. Nobody has decided how a
rule's discount is shared across tax classes and shown on the e-invoice, whether it stacks with a person's
discount, whether it touches a delivery app's price, or who counts a quota that several stores spend.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Apply every kind now | It decides the questions above in passing, in the code that charges guests |
| B | Apply only bill-level percentages now, and refuse the other four kinds | Still undecided: when the rule is evaluated against the terms a bill opened with (ADR-0355), a person's ceiling, stacking, the e-invoice row, and evaluating again when the bill changes |
| C | Say "not applied yet" on the screen | HQ can still publish a promotion that charges full price |
| D | **Refuse to publish, schedule or mint, and take the screen away, until the sale applies them** | HQ waits for the feature |

**D.** A promotion that does nothing is worse than none, because the store advertises it.

**Open:** whether promotions are needed at launch is the owner's product decision, and this record does not
take it. D only stops the cloud from saying a promotion is live.

## Decision

1. **The cloud refuses to publish the `campaigns` node.** The node register marks it withdrawn, and the four
   places a node is written ask the register, as they do for its permission (ADR-0344). The refusal is
   `409 CAMPAIGNS_NOT_APPLIED`.
   - **A publish**: its own, a store group's, a setting's, and a draft as it is saved or published. The
     authored campaign records stay and are still edited through their routes.
   - **A schedule or a release** is refused when it is made. A scheduled publish of `campaigns` that is
     pending is marked refused, once, and not tried again.
   - **A whole layer** is judged by its change: a write that leaves `campaigns` as it stands is not refused
     (ADR-0344 decision 3).
   - **A rollback** keeps the current `campaigns` value, as it keeps a compiled node (ADR-0344 decision 5),
     and says so.
2. **Voucher codes are not minted**, with the same answer.
3. **The console offers neither**: no Campaigns screen in the navigation, and no campaigns row in a release,
   a store group or the pending changes.
4. **The store server stops holding the node.** The rule engine in `pos-core`, its wire type, the authored
   records and the published routes and events stay.
5. **It comes back whole.** The record that turns campaigns on settles the list below. The refusal goes in the change that makes the till apply the kinds
   it then offers, never before.
6. **The spec says so.** `docs/pos-spec.md` §7 marks the campaign model as not built, and names what works
   today: combos on the menu, a price per channel or price list, an item's sale hours, a menu publish set for
   a date, and a person's discount with a reason.

## What the returning record must settle

- What a campaign covers: items and categories, a combo's items and price, delivery apps' orders.
- When a bill-level rule is evaluated, against the terms a bill opened with (ADR-0355) and payments taken one
  at a time (ADR-0220), and again when the bill changes, splits or merges.
- Its share of each tax class, its row on the receipt and the e-invoice, and what the guest page shows.
- Stacking, and whether it counts toward a person's discount ceiling (ADR-0325).
- What a void gives back: the discount, a voucher, a unit of quota; and who counts a quota several stores spend.
- Which clock and time zone a schedule reads.
- How reports count what a campaign cost.

## Configuration

None. A switch would let one tenant turn on a feature that does nothing.

## Consequences accepted

- HQ cannot prepare campaigns ahead of the feature.
- A weekly happy hour is an item of its own, at its own price, sold only in those hours.
- A test store that holds the node keeps it, unread, until it is made again (ADR-0352).
- `console.campaigns.manage` stays in the catalogue and in the console roles that have it. Those roles are
  fixed and no screen lists their permissions, so there is nothing to hide.
- The authoring routes answer but nothing in the console calls them until the feature returns.
