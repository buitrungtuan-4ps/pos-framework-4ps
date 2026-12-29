# ADR-0358 — A void with no settle is folded at once, kept, and folded again when the bill's payment or settle arrives

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-cloud · **Date** 2026-12-29 · Amends
[ADR-0349](0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md) decision 5 (its rollup line) ·
Relates to [ADR-0184](0184-a-settled-bill-is-voided-whole-not-refunded.md),
[ADR-0220](0220-a-bill-takes-its-payments-one-at-a-time.md), [ADR-0305](0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)

## Context

The rollup reads events in the order they arrive. ADR-0349 keeps a void only for a bill the rollup has not
seen. A void can also arrive after its bill was opened and before its settle or a payment, and the settle
would then count in full. The void's payload does not say which case it is.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Hold a void only for a bill never seen | The case above counts a voided bill as sold |
| B | Hold every void until a settle | A bill voided before it was paid never gets one, and its cash is not given back |
| C | **Fold it at once, keep it, and fold it again** | Most kept voids meet no settle |

**C.**

## Decision

1. **A void whose bill has no kept settle is folded as today.** The head also keeps its bill id, event id,
   business date and shift.
2. **When a payment or the settle of that bill arrives later, it is folded, and then the void is folded
   again** by the void, sold, channel and vendor folds. What the first fold gave back is no longer there, so
   nothing is given back twice. The count of events by type does not count it again. After the settle the
   kept void is dropped.
3. **A store keeps at most 256 voids.** Past that, the one with the smallest event id goes. A pass also drops
   those older than `kept_days`, counted back from its newest date. The pass reports how many went.

## Configuration

None. 256 is a constant.

## Consequences accepted

- Most kept voids are of bills that were never paid and never meet a settle.
- A settle that arrives after its void was dropped counts in full.
- Cash the first fold gives back goes to the drawer known at that moment, which is the store's own drawer if
  the shift has not arrived.
