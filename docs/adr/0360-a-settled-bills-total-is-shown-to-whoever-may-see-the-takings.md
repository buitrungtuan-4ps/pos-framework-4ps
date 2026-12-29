# ADR-0360 — A settled bill's total is shown to whoever may see the takings

**Status** Accepted 2026-12-29 by the owner · **Owner** @maintainers-edge · **Date** 2026-12-29 · Amends
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md) decision 3 for one route · Relates to
[ADR-0164](0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md),
[ADR-0184](0184-a-settled-bill-is-voided-whole-not-refunded.md)

## Context

`GET /api/bills/settled` lists today's settled bills with their totals to anybody signed in, so anybody can
add up the takings that `GET /api/reports/takings` keeps for `reports.takings.view`. ADR-0294 says the list
moves under that permission. The till needs the list for more than takings: to reprint a receipt, to void a
paid bill, to learn what came of a settle with no answer, and to know the queue numbers in use. A cashier
does each of these without seeing the takings.

## Options considered

| | Option | Against it |
|---|---|---|
| A | `403` without `reports.takings.view`, as ADR-0294 says | Reprint, void and the re-check of a settle break for a cashier, or need three new reads |
| B | **The list stays open; the totals need the permission** | A cashier looking for a receipt no longer has the amount as a cue |

**B.**

## Decision

1. Anybody signed in reads the list. Each bill's `total_due` is there only for a person whose own role grants
   `reports.takings.view`, as the takings read asks, and is absent otherwise.
2. The till draws the row without an amount. The receipt number, the table or queue number and the time stay.

## Consequences accepted

- A cashier who voids a paid bill still learns what to hand back, from the void's own answer.
- The live feed (`/ws`) still carries `billing.bill.settled` with its total to every paired device, since
  tills share one feed. No screen shows it to a person without the permission, but a person who can read the
  device's traffic can. Closing that needs a feed per person, and is not decided here.
