# ADR-0384 — A report counts an event once, by its id

**Status** Accepted 2026-12-31 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-31 · Extends
[ADR-0305](0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md) · Amends
[ADR-0349](0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md) decision 4 and
[ADR-0381](0381-a-store-compares-its-log-with-the-clouds-once-a-day.md) decision 5 (the warning about reports) ·
Relates to [ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md),
[ADR-0357](0357-the-rollup-reset-empties-the-stores-rows.md)

## Context

The rollup keeps a cursor: the position of the last event it folded. That counts each *row* of the log once.
An event whose row has gone and which the store sends again is a new row at a new position, and is counted
twice. Two things take a row away: a loss, and the archive of its month. The rest of the pass is sound: the
figures and the cursor are written in one transaction, only if the cursor is still the one the pass loaded,
so neither a crash nor a second node can count twice.

The rollup is the only reader that adds up. An invoice is keyed by its event's id, a custom value is set and
not added, and a webhook carries the id for its receiver.

Four ways to *miss* an event were found beside it:

- A store archived in the registry is no longer projected, so what it sends last is never counted.
- A month can be archived out of the log before a stopped projector has read it.
- A settled bill older than `kept_days` is let go of at the end of the pass that counted it. If a replaced
  box sends an old settle in one batch and its void in the next, the void finds no bill.
- One event id stored under two business dates is two rows, and counts twice.

## Options considered

| | Option | Pros | Cons |
|---|---|---|---|
| A | A table of counted ids, one row per event | Simplest to read | About 220 bytes an event with its index: 320 GB a year for 1,000 stores of 4,000 events a day |
| B | Remember ranges of the store's chain numbers | A few bytes a store | A replaced box starts its chain at 1 again, so two real sales share a number and one would be dropped |
| C | Work a day out again from the log when anything late arrives | No memory at all | A day needs the open bills and shifts of the days before it; impossible once a month has left the log; the figure is short until every event is back |
| D | Refuse the event at ingest | Every reader is covered | The log must take it: it lost it |
| E | **The ids each pass counted, packed, 16 bytes each, found by the day inside the id; looked up only for an id below the highest counted** | Exact; nothing is looked up for an event in order; 23 GB a year for 1,000 stores | One more small row per pass |

**E.**

## Decision

1. **`rollup_folded` holds the ids each pass counted**, in the transaction that writes the figures and the
   cursor: a row per store, day and pass, the ids as 16 bytes each. The day is the UTC day of the timestamp
   inside the id, not the business date, so one id is always looked for in one place.
2. **The head keeps the highest id counted.** An event strictly above it was never counted, and no look-up is
   made. For the others, the highest itself among them, the pass loads the ids of the days they name and
   leaves out what is there, and what it has counted itself. The cost follows the events of those days (64 KB
   for 4,000) and not the length of the log.
3. **An event left out moves the cursor and nothing else.** It is counted in the log line of the pass.
4. **Packed, in rows of at most 4,096 ids.** A day's rows are joined when more than 256 of them are not full,
   and when the first event of a later day is counted. The count matters by itself: a box whose clock ran
   ahead mints ids with that one time until time passes it (ADR-0349 decision 8), so its day never ends.
5. **It lives as long as the day rows,** which are never deleted, because a box found in a drawer may send
   events of any age. A reset empties it with the rest of the store's rows.
6. **A store is projected while its log is ahead of its cursor**, whatever its state in the registry.
7. **A month is not taken out of the log while an event of it is still to be counted.** The archive job leaves
   the month for its next run and says so.
8. **A settled bill is kept until both are over:** `kept_days` trading days, and `kept_days` days since the
   rollup last wrote it. A void that arrives more than `kept_days` after its settle was counted still changes
   nothing, as ADR-0305 decision 3 accepts.
9. **The warning `events_resent` stays, and says that the reports count the events once.** It is still news
   that the cloud lost them.

## Configuration

None.

## Consequences accepted

- Reports built before this record know no ids. Nothing runs in production; a reset gives a store its ids.
- About 23 MB a year for a store of 4,000 events a day, beside about 1.5 GB of log.
- A box whose clock ran far ahead leaves a high id behind it. Until time passes it, each pass of that store
  looks up its current day. That is slower and still right.
- A webhook receiver can be sent an event again after a loss. The id is in the message for that.
