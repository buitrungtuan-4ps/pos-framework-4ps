# ADR-0313 — The till shows a person their own discount ceiling

**Status** Accepted 2026-12-25 under the owner's decision (round-2 finding 10, option A); superseded in
part by [ADR-0325](0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md) (decision 2: the
ceiling bounds the sum of a bill's discounts, not each discount) ·
**Owner** @maintainers-architecture · **Date** 2026-12-25 · Extends
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md) decision 6 · Relates to
[ADR-0303](0303-a-roles-discount-ceiling-is-set-per-currency.md),
[ADR-0134](0134-a-currency-says-how-many-decimals-it-has.md)

## Context

Since ADR-0303 each store receives, per person, a discount ceiling already resolved to the store's
currency (`discount_ceiling_minor` on the `permissions` node). The edge enforces it: a discount above
it needs `billing.discount.override_ceiling` and an approver; an absent figure is zero. The till never
sees the figure. It says "A discount above your limit needs a manager's code and PIN" without the
number, so a cashier learns their limit by being refused, and a manager is called for discounts the
cashier could have kept within it. The owner decided (2026-12-25) that the till shows the signed-in
person their own ceiling, in the store's currency, before they try.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. **The edge adds the person's resolved ceiling to `GET /api/session`** | One read the till already makes on sign-in and on every config refresh; the figure is the one the edge enforces; additive | One more field on a busy answer |
| B. A new route, `GET /api/me/discount-ceiling` | Narrow | A second call and a second permission story for one number |
| C. The till reads the `permissions` node | None | The node holds every person's figures; the till must not see other people's |

Option **A**.

## Decision

1. **The field.** `GET /api/session` gains `discount_ceiling`, a money object (`naming-and-api.md`
   §3.2: `{currency_code, amount_minor}`) in the store's currency: the figure the edge would apply to
   the signed-in person's next discount, read through the same `discount_ceiling_for` the discount
   route reads. An absent figure on the node is sent as **zero**, because zero is what the edge
   enforces; the till does not have to know that rule. It is present whenever somebody is signed in
   and absent when nobody is. Additive: older tills ignore it; the OpenAPI document, the route map and
   the till's generated types are regenerated from the handler, as for every field.
2. **Per discount, not per bill.** The edge compares each discount with the ceiling on its own
   (`over_ceiling`), so the till words it as the most one discount may take off without a manager.
3. **Shown where the discount is typed.** The discount panel shows "Your limit: 20,000₫" (formatted
   in the currency's own decimals, ADR-0134) when the person holds `billing.discount.apply`, and "Every
   discount needs a manager" when the figure is zero. When the store enforces each person's own set
   and the typed amount is above the figure, the panel asks for the approver before sending instead
   of after a refusal. The edge stays the authority: a ceiling changed by a publish while the panel is
   open is applied as published, and the till's figure refreshes with the next session read.
4. **No personal data, no new permission.** The figure is about the person reading it and goes only
   to the device they are signed in on; it is never logged. No permission, port, event, `pos-proto`
   type or protocol version changes.

## Consequences accepted

- A cashier sees what they may give without a manager, so fewer refused attempts and fewer manager
  calls; a manager sees their own figure too.
- `GET /api/session` grows by one field; its snapshot and generated types change additively.
- A percentage discount (ADR-0314) is checked against the same figure after it is converted to an
  amount, so the till can show the limit but cannot always say in advance whether a percentage is
  within it; the edge's answer decides.
