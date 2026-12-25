# ADR-0325 — The discount ceiling bounds the sum of the discounts on one bill

**Status** Accepted 2026-12-25 under the owner's decision (UI standard proposal v2, decision D-15:
"the ceiling applies to the whole bill") · **Owner** @maintainers-architecture · **Date** 2026-12-25 ·
Supersedes [ADR-0313](0313-the-till-shows-a-person-their-own-discount-ceiling.md) decision 2 ·
Relates to [ADR-0303](0303-a-roles-discount-ceiling-is-set-per-currency.md),
[ADR-0314](0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md),
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md),
[ADR-0028](0028-settlement-and-payment-invariant.md)

## Context

A person's discount ceiling (ADR-0303) is the most they may take off without
`billing.discount.override_ceiling` and an approver. The edge compares **each discount on its own**
with it: `pos_core::decision::over_ceiling(amount, ceiling)`, called from `require_reduction` and from
the edge's `discount_approver`. ADR-0313 decision 2 recorded that rule. So under a 20,000₫ ceiling,
five discounts of 20,000₫ clear a 100,000₫ bill and no manager is asked. The owner decided that the
ceiling bounds **the sum of all discounts on one bill**.

What exists today:

- A manual discount is bill-level (`billing.discount.applied` with no `order_line_id`), entered as
  an amount or as a rate. A rate is converted once to an amount by `billing.discount_rate_rounding`
  (ADR-0314).
- A comp is its own reduction, with its own manager-only permission and its own event.
- A campaign discount carries a `campaign_id`.
- The bill projection already sums a bill's discounts and comps (`BillRecord::reductions`).
- `refuse_reductions_past` already reasons about the sum, not the single reduction.

## Options considered

**Which discounts count**

| Option | Against it |
|---|---|
| Every reduction (discounts, comps, campaigns, fee waives) | A comp and a waive have their own permissions, and a campaign is a rule, not a person. Counting them would make a cashier's ceiling shrink because a manager comped a dish |
| **Discounts a person gave on the bill, whoever gave them** | Chosen |
| Only the acting person's own discounts on the bill | Two cashiers each give their ceiling on one bill. That is the hole the owner closed, moved to a second person |

**A discount that would cross the ceiling**

| Option | Against it |
|---|---|
| Clip it to the remaining headroom and apply the rest | Applies an amount nobody typed or told the guest. For a rate, the recorded `rate` would no longer match `amount` (ADR-0314 decision 6). The reason code was chosen for the typed amount |
| **Refuse it without an approver, as today, and show the remaining headroom; the till offers "apply the headroom instead" as its own explicit act** | Chosen. One more tap when the cashier accepts the smaller amount |

## Decision

1. **What the ceiling bounds.** For a discount on a bill, the edge compares the person's ceiling
   with **D + a**:
   - **D** is the sum of the person-given discounts the bill carries before this one. These are
     `billing.discount.applied` with kind `DISCOUNT` and no `campaign_id`, at bill level or (when a
     line-level discount is built) at line level, whoever gave them and whether or not an approver
     let them past. Comps, fee waives and campaign discounts do not count.
   - **a** is this discount's amount.

   The discount needs `billing.discount.override_ceiling` and an approver when **D + a > ceiling**.
   An absent ceiling is still zero (ADR-0313 decision 1). D counts what the bill carries as the
   projection holds it. After a split, each part carries its share of the stored discount amounts
   (`pos-proto` `money.rs`), and after a merge the bill carries the sum.
2. **Integers, one rounding, in a fixed place.** Everything is in the store currency's minor unit,
   with `Money::checked_add` and `checked_sub`. The comparison reads the sign of
   `ceiling − (D + a)`, because `Money` is not `Ord`. A currency mismatch is a refusal, as today.
   The comparison involves no rounding. A rate discount is first converted to **a** by ADR-0314's
   `discount_from_rate`, with the store's `billing.discount_rate_rounding`, and only then counted.
   The remaining **headroom** is `max(0, ceiling − D)`, exact.
3. **Crossing the ceiling is refused, not clipped.** Without an approver, a discount with
   D + a > ceiling is refused exactly as an over-ceiling discount is today: the domain names the
   missing `billing.discount.override_ceiling`, and the till asks for a manager. The edge never
   changes the amount it was sent. On that refusal the till offers two acts, and the cashier
   chooses: **"Áp dụng {headroom} thay thế"**, which sends a new discount of the headroom as an
   amount with the same reason, or **ask for a manager** for the full amount. The first is not
   offered when the headroom is zero.
4. **Manager override stays.** With an approver who holds the override, the whole discount is
   applied. The `security.permission.overridden` record's `exceeded_by` is **the part of this
   discount above the headroom**: `a − headroom`, which is all of `a` when D already meets the
   ceiling. Summing `exceeded_by` over a bill therefore gives how far the bill went past the
   ceiling, with nothing counted twice. For the bill's first discount this is the same figure as
   today. A discount approved past the ceiling still counts in D, so after one override every
   further discount on that bill needs a manager.
5. **The till shows the headroom.** The edge's bill totals answer (the `BillTotals` every discount,
   comp and bill read returns) gains an additive money field, `manual_discount_total`: D for that
   bill, in the store's currency. It is a fact about the bill, not about a person. The till
   computes the headroom from it and ADR-0313's `discount_ceiling` on the session. The discount
   panel shows "Hạn mức của bạn: 20.000₫ · Còn lại trên hóa đơn này: 5.000₫", formatted by the
   store's published format (ADR-0136). It shows "Mọi giảm giá trên hóa đơn này cần quản lý" when
   the headroom is zero. Where the store enforces each person's own set, the panel asks for the
   approver before sending when the typed amount is above the headroom. A rate is compared after
   the till's own estimate of its amount, and the edge's answer decides (ADR-0313's consequence
   stays). After any discount, and after a refusal, the till redraws from the edge's answer. The
   edge stays the authority when another device discounted the same bill in between.
6. **Where the rule lives.** The rule is in `pos-core`. `over_ceiling` takes D beside the amount
   and the ceiling, and a `discount_headroom(ceiling, D)` sits beside it. `BillCommand::Reduce`
   gains D as `discounted`, passed in by the caller as `applied` is. The edge reads D from the
   projection it already sums. `pos-core` stays pure: no clock, no I/O.
7. **Events, permissions and the wire.**
   - No event is added or changed. D is derived from the existing `billing.discount.applied`.
   - `exceeded_by` keeps its type and its meaning ("how far over"), now measured against the bill.
   - No permission is added, renamed or redefined. The text of `billing.discount.apply`, "up to the
     role's configured ceiling", now reads per bill in `docs/permissions.md`, with no id change.
   - `GET /api/session`'s `discount_ceiling` keeps its shape. Its description changes from "the most
     one discount may take off" to "the most a bill's discounts may come to".
   - The bill totals answer grows by one field. Its snapshot, the OpenAPI document and the till's
     generated types change additively.
   - No `pos-proto` type or `PROTOCOL_VERSION` changes. The rule runs at the edge, so a store moves
     to it with its edge release.

## Consequences accepted

- A cashier who gave discounts up to their ceiling on a bill needs a manager for the next one on
  that bill. That is the point of the decision. Manager calls rise on bills that today collect
  several small discounts.
- The rule changes with an edge release. In a store whose devices are on mixed releases, the edge
  decides, so every device follows the edge's rule. An older till does not show the headroom, and
  learns it from the refusal, as before ADR-0313 (upgrade note).
- Splitting a bill and discounting each part up to the ceiling is still possible. A split needs its
  own permission and is on the record. Counting across every bill of an order is not built: no case
  asks for it yet, and it would need a projection the edge does not keep.
- Reports that read `exceeded_by` stay correct for a bill's first discount. For later ones they now
  read the part past the bill's headroom, which is what "over the ceiling" means under this rule.
- ADR-0313 decisions 1, 3 and 4 stand. Decision 3's panel wording follows decision 5 here.
