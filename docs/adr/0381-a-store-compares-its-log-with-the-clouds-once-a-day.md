# ADR-0381 — A store compares its log with the cloud's once a day, by business day

**Status** Accepted 2026-12-30 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0040](0040-reconciliation.md), whose store side was never built · Relates to
[ADR-0078](0078-sync-and-ota-closure.md), [ADR-0131](0131-a-chained-event-log.md),
[ADR-0132](0132-the-cloud-recomputes-the-chain-it-holds.md),
[ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md),
[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)

## Context

A store sends each event until the cloud acknowledges it, and then never again. If the cloud loses one after
that (a restore from an older backup, a fault), nobody notices. The chain check of ADR-0132 calls such a gap
"incomplete", and leaves it to reconciliation, which no store asks for.

What exists: `POST /sync/stores/{store_id}/reconcile` takes a list of event ids and answers with the ones the
cloud does not hold, and each call is kept as a run the console lists. It is exact. But a store that sends
4,000 events a day and keeps 90 days would send 360,000 ids, about 10 MB, to hear "none" almost every time.

A store has one event stream, its log, and one chain through it. So "per stream and business day" is per
store and business day.

## Options considered

| | Option | Pros | Cons |
|---|---|---|---|
| A | The store sends every id it holds, daily, to the route that exists | Exact; nothing new in the cloud | 10 MB and 360,000 index look-ups per store per day; says nothing of days the store has deleted |
| B | The cloud looks for gaps in the chain positions it holds | No request from the store | It reads and parses every envelope, since the position is inside it; it cannot see a loss at the end of the log; the cloud cannot ask a store for anything |
| C | **The store sends a count and the last chain hash per business day; ids only for a day that differs** | About 15 KB per store per day; the route that exists does the exact step; covers days the store has deleted | A second route; a small table in the store and one in the cloud |

**C.**

## Decision

1. **The store keeps a total for each business day**, in a table written in the same transaction as the
   events: how many events it committed for that day, and the position, id and chain hash of the last. Events
   that age out (ADR-0145) leave the total standing, so a day no longer held can still be compared. A store
   database from before this record is made again (ADR-0352); no totals are computed for old events.
2. **When it asks.** Once every 24 hours, at a quiet moment (the rule an update waits for), and only when the
   outbox is empty, so what is on its way is never called missing. If no quiet moment comes within four hours
   it asks as soon as the outbox is empty. The day counts from the last comparison that finished, so a store
   back from a long time offline is overdue, and asks as soon as it has sent what it held. The first
   comparison after a start waits 15 minutes, and up to an hour more by a figure drawn from the store's id,
   so that a fleet restarted together does not ask together. A failed one is tried again after 15 minutes.
3. **What it sends.** `POST /sync/stores/{store_id}/reconcile/days`: for each of its newest 100 business days,
   without the current one, the date, the count, the last event's id and its chain hash. At most 100 days a
   request. No event body, no name, no amount.
4. **What the cloud answers.** The days that differ: another count, or a last event it does not hold, or one
   whose hash it computes differently. A day in a month archived for that store (ADR-0308) is not compared, so
   an archived event is never asked for again. Nor is a day in a month whose partition is detached to be
   archived, before a run is recorded: its events have left the log on purpose, and every archive would
   otherwise raise a false alert. The comparison is recorded as a run in the history the console
   already shows.
5. **What happens to a difference.** Newest day first, the store sends the ids it still holds of that day to
   the route that exists, and sends the events the cloud names through the ordinary event route. Ingest
   ignores one it already has, gives a new one a new position, and so every reader takes it (ADR-0349). The
   store sends one batch of at most 256 events each 10 seconds, so its own sales keep their place. The run
   says how many events were sent again, and the alert `events_resent` (Warning) names the store: a rollup
   whose rows outlived the loss folds such an event a second time, because it knows events by their position
   and not by their id, so its reports may count them twice until the reset builds them again (ADR-0357). The
   alert stays until a person acknowledges it, since nothing tells the cloud that the reports are right.
6. **What cannot be repaired is an alert.** After that the store sends its totals once more, marked
   `resent` with the number of events sent again. For each day where the cloud still has fewer events than the store counted, or a different last
   event, the cloud keeps a row, and the alert `events_missing` (Critical) stands for the store with the days
   and the number of events. HQ may acknowledge it, with a reason of at most 280 characters and the permission
   every alert asks for. The reason is kept with those days and in the audit trail, the alert closes and stays
   in the history, and those days raise it no more unless one becomes short of more. The general
   acknowledgement did not do this: it asked for no reason, and left the alert standing. A row goes when a
   later comparison finds the day whole. One nobody has acknowledged goes too when its day is no longer
   compared, and an acknowledged one stays. The alert clears when no row is left that is not acknowledged.
7. **A cloud that holds more than the store is not a loss.** It is what a replaced box looks like. The ids are
   compared, and nothing is kept.
8. **The credential is the one the box has.** Both routes take the scope the existing one does. No port, no
   `pos-proto` event and no protocol version changes.

## What it costs

| | One store | 1,000 stores |
|---|---|---|
| Requests a day, nothing missing | 1, about 15 KB | 1,000, about 15 MB, one every 5 s if spread over opening hours |
| The cloud's query | about 75 ms warm for 100 days of 4,000 events (measured on a shared 4-core machine, index only) | about 75 s of one core a day |
| Rows kept | 1 run a day | 365,000 small rows a year |
| One lost day of 4,000 events | 16 batches, under 3 minutes | 16,000 batches at about 25,600 events a second, below the 34,000 measured for ingest |
| 90 lost days | about 4 hours | the same, with little ingest left over; an operator restores a backup first |

The store pays one small update per event, in the transaction that commits it.

## Configuration

None. The times above are constants: no store has a reason to differ.

## Consequences accepted

- A loss is found within about a day, not at once. The current day is compared the day after.
- A loss is hidden where one day has both events only an earlier box had and events this box has deleted.
- A day whose last event the cloud holds with another content cannot be repaired by sending it again. It is
  the same alert, and the chain check says where the log disagrees.
- The number of events sent again is kept in the store server's memory until the cloud has been told. If the
  process stops in between, the run and the warning count only what was sent after.
- A stream over NATS (ADR-0089) is compared too, and what is missing is sent again over HTTPS.
