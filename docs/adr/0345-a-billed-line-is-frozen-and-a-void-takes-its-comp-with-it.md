# ADR-0345 — A billed line is frozen, and a void takes its comp with it

**Status** Accepted 2026-12-28 (owner) · **Owner** @maintainers · **Date** 2026-12-28 · Extends
[ADR-0128](0128-a-bill-splits-and-merges.md) decision 9 and
[ADR-0219](0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md) decisions 1 and 2 ·
Relates to [ADR-0220](0220-a-bill-takes-its-payments-one-at-a-time.md) decision 4,
[ADR-0263](0263-a-line-never-sent-to-the-kitchen-is-removed-without-a-reason.md)

## Context

A bill names the lines it covers when it opens (ADR-0128 decision 9). Adding a line and changing its
price are refused from then on. Removing a line, changing its quantity and voiding it or one of its
dishes are not (`pos-spec.md` §5 said the bill's total follows such a change), and the bill's comps, discounts and payments do not follow. So a dish given away and
then voided leaves its comp behind, on the dishes the guest still pays for, and the lines of a paid bill
can differ from the receipt the guest holds.

A comp also outlives its bill: after a bill is voided, the next one charges the dish and refuses to give
it away again.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Refuse every change while a bill is open; staff void the bill and open another | Each correction needs a manager for the bill's void |
| B | **Refuse edits; allow a void on an open bill, its comp going with it** | Changing an unsent line's quantity on an open bill, allowed until now, becomes a void or a new bill |
| C | Allow every change and work the reductions out again | A discount somebody approved becomes another figure |

**B.** Who may void stays each role's permissions, as today.

## Decision

1. **A billed line is not edited.** Removing a line, changing its quantity and voiding one dish of a
   combo are refused (`BILL_ALREADY_OPEN`) while an open or paid bill covers the line. A line on a paid
   bill is not voided either: a paid sale is changed by voiding or correcting the bill.
2. **A line on an open bill may be voided**, with the reason and permission of any void, and its comp
   comes off the bill with it. The void is refused where it would leave a bill nobody can pay: below what
   has been paid towards it (`BILL_PART_PAID`), with discounts and other comps above the lines left, or
   for a line comped on a bill since split or merged, whose comp is shared out.
3. **A comp ends with the bill it was given on.** Voiding the bill clears it, and the line can be comped
   on the next one.
4. **No event changes.** The comp taken off is worked out from the events already recorded, live and on
   replay. A paid bill keeps the figures it was paid at.
5. **The till offers what the edge allows:** on a billed line, **Void** in place of the quantity keys and
   Remove.

## Configuration

Nothing new. Who may void or comp, and with whose approval, is each role's permissions (ADR-0158), and
why is the store's reason list (ADR-0115). That a bill covers frozen lines is fixed: it is money
integrity, as in ADR-0219.

## Consequences accepted

- Staff who edited an order after asking for its bill void the line, with a reason, or void the bill.
- A comped dish on a split table is voided only by merging back or voiding the bill.
- An open bill whose comped line was voided before the update owes the right amount after the restart, so
  its total can rise.
