# ADR-0347 — An invoice sequence outlives the events that recorded it

**Status** Accepted 2026-12-28 (design review, delegated by the owner) · **Owner** @maintainers · **Date** 2026-12-28 · Extends
[ADR-0225](0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md) decision 2 and
[ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md) · Relates to
[ADR-0025](0025-receipt-number-authority.md),
[ADR-0251](0251-a-vendor-numbered-invoice-waits-for-its-number-and-the-store-learns-it.md)

## Context

ADR-0225 decision 2 says a symbol's sequence is gapless and never reused. The store continues it from the
invoice events in its log, and that log is the only place the last number is kept. ADR-0145 deletes synced
events after the store's `event_log_days`. A symbol nobody used within that window, such as the one a
`HYBRID` store uses only while offline, has no event left to continue from.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Never delete a symbol's newest invoice event | Deletion is a prefix in commit order: one kept event keeps every event after it |
| B | A counter written with every invoice | One more write on each sale for a fact the log already holds |
| C | **The delete writes the last number it is about to lose** | A symbol's last number is in one of two places |

**C.**

## Decision

1. **Retention keeps the number.** When it deletes invoice events, it writes the highest number of each
   symbol among them to the store's `invoice_counters` table, in the same transaction. An invoice event it
   cannot read stops the delete.
2. **A start takes the higher.** The store rebuilds its sequences from the log, then raises each to its
   counter. Every number the vendor gave under a symbol, as the store's `einvoice` node lists it, raises
   that symbol too, also for a bill whose invoice event is gone (ADR-0251 decision 5).
3. **The table is the store's own.** It is never sent to the cloud, holds no personal data, and travels
   with the database file in an archive or a backup.

## Configuration

None. A legal sequence that restarted would not be a choice.

## Consequences accepted

- Numbers already deleted before this release are not recovered. A store that uses an offline symbol, or
  issues only on request, is checked in the cloud's invoice list before it is switched on.
- A replacement box, or one restored from an older archive, may know a lower number. ADR-0225 decision 2
  covers it: the box gets a new symbol. Restoring onto the same symbol is not covered; there is no
  invoice floor from the cloud, as ADR-0149 gives receipts.
- An invoice issued without a number whose event is deleted before the vendor's number arrives is no
  longer waited for after a restart. The node's list still raises the sequence once the number is there; a
  store switched to numbering for itself before that is the case left.
- An unreadable invoice event stops the clearing for good, and a start refuses it as well. A log that
  grows is preferred to a legal number used twice.
- An older release ignores the table, so a rollback of the program loses nothing the table holds.
