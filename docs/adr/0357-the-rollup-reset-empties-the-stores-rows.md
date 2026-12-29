# ADR-0357 — The rollup reset empties the store's rows, and refuses a store with a month out of the log

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-cloud · **Date** 2026-12-29 · Amends
[ADR-0351](0351-every-event-is-chained-and-positioned-from-the-first-one.md) decision 9 (its last sentence) ·
Relates to [ADR-0036](0036-materialised-rollups.md), [ADR-0305](0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md),
[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md),
[ADR-0352](0352-what-is-published-starts-at-launch-and-code-for-earlier-data-is-removed.md)

## Context

`POST /admin/stores/{id}/rollups/reset` is there to build a store's reports again from its events. Since
ADR-0305 the reports read the store's rows, and the reset still writes only the older form, one value for a
whole store, which nothing reads. It answers 204 and changes nothing. ADR-0352 removes that form.

Events of an old month may have been archived and taken out of the log. A rebuild cannot bring their days
back.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Remove the route | A new figure reaches past days only by a rebuild, and other records name it as the remedy |
| B | Empty the rows and keep the days older than the oldest event held | A late event for an archived month is held too, so "oldest" is no boundary, and what was open at the boundary is lost |
| C | **Empty the rows, and refuse a store with a month out of the log** | An operator restores the month first |

**C.**

## Decision

1. **The reset deletes the store's head, day and kept rows in one transaction, head first.** A pass at work
   meets the missing head as a conflict, and the next pass folds the log from its start.
2. **It answers 409 and changes nothing** when the store has an archive run whose objects were deleted, a run
   whose month is not restored and held past today, or when a month is detached from the log.
3. **A restore stamps its hold when it has finished.** A hold without the stamp does not count.

## Configuration

None.

## Consequences accepted

- A store whose archive was deleted is never reset: its day rows are the only record of those days.
- A month the archive job takes during a rebuild is missing from the reports until it is restored and the
  store is reset again.
- Until the pass ends, the store's reports read short.
