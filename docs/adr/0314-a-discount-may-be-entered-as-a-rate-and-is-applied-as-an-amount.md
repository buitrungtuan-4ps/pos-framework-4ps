# ADR-0314 — A discount may be entered as a rate, and is applied as an amount

**Status** Accepted 2026-12-25 under the owner's decision (round-2 finding 10, option B) ·
**Owner** @maintainers-architecture · **Date** 2026-12-25 · Relates to
[ADR-0028](0028-settlement-and-payment-invariant.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md),
[ADR-0303](0303-a-roles-discount-ceiling-is-set-per-currency.md),
[ADR-0313](0313-the-till-shows-a-person-their-own-discount-ceiling.md)

## Context

`POST /api/bills/{id}/discount` takes an amount in minor units and nothing else, and
`billing.discount.applied` records that amount. Staff think in percentages ("10% for a regular"), so
today they work the figure out in their heads, and two cashiers give the same guest different
discounts. The owner decided (2026-12-25) that a discount can be entered as a percentage, converted
to an integer amount when it is applied, with a configurable rounding rule, and checked against the
same per-currency ceiling. Money and floating point: every figure stays an integer in the minor unit
and a rate is an exact `Ratio` (`pos_proto::money`), never a float.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. The till converts the percentage and sends an amount | No edge change | The till does not own the price book (§14.2); a second opinion about the bill; nothing records what was entered |
| B. **The edge converts it, in `pos-core`, with a published rounding mode, and records the amount (and the rate as extra data)** | One arithmetic, tested once; the ceiling and every report keep reading an amount; the rate stays auditable | One request field, one event field, two settings |
| C. A percentage is its own kind of reduction, re-applied whenever the bill changes | Follows the bill as lines are added | The discount's amount would move after it was approved and after the ceiling was checked; every report would have to recompute it |

Option **B**.

## Decision

1. **The request.** The discount route takes exactly one of `amount` (as today) or `rate`, an exact
   `Ratio` (`{numerator, denominator}`) with `0 < numerator ≤ denominator`, so from just above 0% up to
   100%. Both or neither is `400`. `amount` becomes optional in the request schema, which an existing
   client never notices.
2. **What the rate is a rate of.** The bill's **remaining reducible base** when the discount is applied:
   its pre-tax base (`reducible`, what `refuse_reductions_past` already bounds) less every discount
   and comp already on it. So 100% takes off everything that is left, a rate can never take the bill
   below nothing, and two 10% discounts are 10% and then 10% of the rest.
3. **Conversion, once.** `pos_core::discount::discount_from_rate` computes `remaining × rate` through
   `div_round` in 128-bit integers and rounds it to the minor unit by the store's mode. The result is
   then an ordinary amount: the same validation, the same ceiling check (ADR-0303, ADR-0313), the same
   approver step, the same event and allocation over tax classes. The amount is fixed when it is
   applied and does not move if lines are added later (option C refused). A rate that rounds to
   nothing is refused `409` with `DISCOUNT_ROUNDS_TO_NOTHING`.
4. **Rounding is a setting.** `billing.discount_rate_rounding`, a choice of
   `DISCOUNT_ROUNDING_HALF_UP` (default: half a minor unit or more rounds up, the tax default too),
   `DISCOUNT_ROUNDING_DOWN` (the fraction is dropped: the store never gives more than the exact
   figure), `DISCOUNT_ROUNDING_UP` (any fraction rounds up: the guest never gets less) and
   `DISCOUNT_ROUNDING_HALF_EVEN`. Authored at tenant, brand, store-group or store scope like every
   setting (ADR-0160 decision 3). A country pack may seed a value for its new stores through
   `setting_defaults` (ADR-0183); no pack does yet, because no country's rule has been asked for.
   **A live per-country scope for settings does not exist** (the scopes are tenant, brand, store group
   and store; a country appears only as a pack seed or as a grant scope). A chain that wants one rule
   per country authors it on a store group per country. Because a store's currency follows its
   country, per country is also per currency.
5. **Which entry the till offers is a setting.** `billing.discount_entry`: `DISCOUNT_ENTRY_AMOUNT_AND_RATE`
   (default), `DISCOUNT_ENTRY_AMOUNT` or `DISCOUNT_ENTRY_RATE`, same scopes. The till reads it from
   the menu answer, beside `check_before_payment`, and offers what it allows; the edge refuses the
   other form with `409` `DISCOUNT_ENTRY_OFF` (honour or hide, ADR-0160 decision 5).
6. **What is recorded.** `billing.discount.applied` keeps `amount` as the authoritative figure and
   gains an optional `rate`, present only when the discount was entered as one: what the person
   typed, for audit and for reports that count "10% discounts". Additive: schema version 1 and
   `PROTOCOL_VERSION` stay (ADR-0024); an older reader ignores it. The override record's `exceeded_by`
   is computed from the converted amount, as today. The receipt prints the discount as an amount, as
   today; no receipt field changes.
7. **Out of scope.** A role ceiling expressed as a percentage (the ceiling stays per currency,
   ADR-0303), line-level discounts (they will take the same `rate` rule when they exist), and a
   package act for a fixed-rate button: the action catalogue's `billing.bill.discount` stays
   amount-only, and a rate parameter kind is a later catalogue change with its own record (ADR-0191).

## Consequences accepted

- One arithmetic for percentages, in `pos-core`, with property tests; the till never computes money.
- The till cannot know before sending whether a rate is within the person's ceiling; the edge's
  answer (`APPROVAL_REQUIRED`) asks for the manager, as for an amount today.
- `pos-proto` gains a request field, an event field, two settings and their wire enums, all additive;
  this record is the ADR AGENTS.md §7 asks for before changing how money is computed.
- Rounding a rate always moves the result by less than one minor unit, in the direction the store
  chose; the mode in force when the discount is applied decides, so change it outside trading hours.
