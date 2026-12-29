# ADR-0355 — A bill keeps the terms it opened with, and a setting says whether its rates may be taken again

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Supersedes
[ADR-0162](0162-a-bill-is-taxed-at-the-rates-of-one-stated-moment.md) · Extends
[ADR-0128](0128-a-bill-splits-and-merges.md), [ADR-0159](0159-a-fee-is-configuration.md) · Relates to
[ADR-0028](0028-settlement-and-payment-invariant.md), [ADR-0219](0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md),
[ADR-0269](0269-the-console-shows-a-countrys-content-from-its-pack.md)

## Context

A bill's lines, their prices and its fee rules are fixed when it opens. Its totals are not: every read,
payment and settle computes them from the store's current rate table, price posture, cash rounding, tax
rounding and currency. A publish during a meal changes a bill whose pre-bill is on the table, and can
leave a part-paid bill owing less than was paid. ADR-0162 proposed the fix and waited on an accountant.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep reading the current values | The total depends on when the till asks |
| B | Freeze everything, always | Cannot follow a rate that the law changes between order and payment |
| C | **Freeze everything at open; a setting lets the rates alone be taken again, by a recorded act** | One field, one event, one setting |

**C.**

## Decision

1. **A bill records its terms when it opens.** `billing.bill.opened` gains `tax_terms`, additive: the
   rate rows for the bill's channel with their components, `prices_include_tax`, the cash rounding
   increment, the tax rounding mode and scope, the currency, and the tax point in force. A bill with
   none, opened before this record, is computed from the store's current values as before.
2. **Every figure of an open bill comes from its terms**: the read, the check, what remains after a
   payment, and the settle. Fee rules stay as ADR-0159 has them. A line keeps the price and combo tax
   mode it was rung with.
3. **Split and merge.** A part of a split inherits its source's terms, since it is the same bill in
   pieces. A merge is refused, `BILL_TERMS_DIFFER`, when the bills' terms differ.
4. **Before a bill opens** an order's figures are a quote from the current values. A printed check is
   stale when the bill no longer comes to what it showed.
5. **The tax point is a published setting.** `locale.tax_point`:
   - `TAX_POINT_BILL_OPENED`: the terms stand until the bill settles.
   - `TAX_POINT_SETTLED`: the **rates** may be taken again, and nothing else. Posture, both roundings,
     currency and fees are never re-read.
6. **Under `SETTLED`, rates are taken again by an act, never silently.** A payment or settle on a bill
   with no payment yet, whose rates differ from the store's current rows, is refused
   `BILL_RATES_CHANGED` and takes nothing. `POST /api/bills/{id}/retax`, under `billing.bill.open`,
   records `billing.bill.retaxed` (a new event: `bill_id` and the new rows). The check prints again
   where the store asks for one before payment. A bill that already holds a payment, or is held by a
   card (ADR-0353), keeps its rates to its settle.
7. **The settled bill says what it used.** `tax_lines` already carries each class's rate.

## Configuration

- `locale.tax_point`, scopes as `locale.tax_rounding`, **default `TAX_POINT_SETTLED`**. It is the
  conservative value: a rate that changes between order and payment is not missed, at the price of one
  refused payment and a reprint. **To be confirmed by the accountant for each country**, Vietnam first.
  The console shows that note beside the setting. A country pack states another starting value only once
  its accountant has confirmed it. None does today.
- Whether a part-paid bill may keep its earlier rates across a rate change is **to be confirmed by the
  accountant**. Until then it keeps them, which never moves money already taken.
- Fixed: the terms are frozen at open, and a refused payment writes nothing.

## Consequences accepted

- One additive field, one new event, one route, one setting and two refusal reasons. Snapshots grow.
- A publish no longer changes an open bill. A rate typo fixed during service reaches the next bill, or
  this one through the act of decision 6.
- An order with no bill yet still follows the current values. A change of posture or currency while
  orders are open misreads their lines. That is a store re-configuration, and a guard for it is
  separate work.
- How a comp is taxed stays as ADR-0219 left it.
- No statement here is a legal finding. Each default stands until an accountant says otherwise.
