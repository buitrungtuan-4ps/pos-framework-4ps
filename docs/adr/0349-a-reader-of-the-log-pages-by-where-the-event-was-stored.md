# ADR-0349 — A reader of the log pages by where the event was stored, not by its id

**Status** Accepted 2026-12-28 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-28 · Extends
[ADR-0026](0026-port-shapes.md) §3,
[ADR-0036](0036-materialised-rollups.md),
[ADR-0241](0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md) and
[ADR-0305](0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md) · Relates to
[ADR-0040](0040-reconciliation.md), [ADR-0123](0123-a-superseded-box-opens-nothing-new.md),
[ADR-0131](0131-a-chained-event-log.md), [ADR-0225](0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md)

## Context

Four cloud readers keep a cursor and read `event_id > cursor`: the rollup projector, custom values, webhook
delivery and the e-invoice feed. An event stored later with a smaller id is never read. That happens when a
replaced box drains its outbox after the new box has traded (ADR-0123), when reconciliation re-pushes a gap
(ADR-0040), and when a store's clock goes back across a restart. A report then misses revenue, a receiver
misses an event, and an issued invoice is never submitted. ADR-0026 §3 forbade this cursor for the outbox
and left it in place for readers.

On the store, the id generator starts from nothing at each start, so a clock that went back mints ids below
ones already stored. The start-up replay reads in id order, though the store has kept its commit order in
`seq` since ADR-0131.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the id cursor and re-read a window behind it | Every fold must then be idempotent per event; the rollup's is not; the window is a guess |
| B | A position per row, readers held behind the oldest open transaction (`xmin`) | One long transaction anywhere in the cell stalls every reader of every store |
| C | **A position per row, appends to one store taken one at a time** | A store's batches queue behind each other for one commit |

**C.** A store sends its batches one after another already, so the queue is short.

## Decision

1. **A position.** Each row of the cloud's log carries a `position`, taken from one sequence when the row is
   stored, in the batch's own order. Rows stored before this decision keep position 0. A row restored from
   an archive is stored at position 0. A re-pushed event that is already stored keeps the position it has.
2. **One append per store at a time.** An append first locks its store's row in `store_log_heads`, and holds
   it to its commit. Positions therefore become visible in order within a store, and a reader that has read
   position n has been shown every lower one.
3. **The port.** `EventStore` gains `read_committed(store, after, limit)`, which returns events with their
   `LogPosition`: a position and an event id, ordered by both. The contract gains a fifth clause: a reader
   that continues from the last position it was given reads every stored event exactly once, whatever the
   ids of events stored later. SQLite answers from `seq`, with the records from before the chain first, in
   id order, at position 0. `read` stays, in id order, for whole-log scans that keep no cursor.
4. **The four readers** keep a `LogPosition`. Each cursor table gains a position column that defaults to 0,
   so an existing cursor reads as (0, its id) and means what it meant. The readers change while every
   position is still 0, which changes nothing; positions are switched on last, by one migration.
5. **Order is the order of arrival.** For one box that is its commit order. Across boxes, or after a
   re-pushed gap, an event can arrive before the one it follows, and each reader takes that as follows.
   - Rollup: a void of a bill the rollup has not seen is kept in the head, bounded, and folded straight
     after that bill's settle when it arrives. A settle whose order was never seen opened counts in full,
     under "not recorded" for channel and mix, as it does today.
   - E-invoice: a void that finds no invoice for its bill is kept in a table and applied when the invoice
     is recorded. Every row stays keyed by its event's id, so reading an event twice submits nothing twice.
   - Webhooks: events are delivered in arrival order. A receiver orders by `event_time` if it needs to.
   - Custom values: the last value to arrive wins.
6. **A late batch is counted and alerted.** The head row holds the store's highest stored id. An append
   that stores events below it adds to the row's late count and time, and logs the store and the count. A
   new alert, `events_arrived_late` (Warning), fires per store for 24 hours after the last one and clears
   by itself. Nothing is refused.
7. **What was skipped is repaired per store, by an operator, after a dry run.** A candidate is a position-0
   event stored after an event of its store with a higher id (`ingested_at`).
   - E-invoice: candidates are fed again; the keys of decision 5 record only what is missing.
   - Rollup: the store's rows are emptied and folded again from the log. The reset route is made to empty
     the rows, and refuses a store that has a month archived and no longer held.
   - Custom values: a candidate is applied only where the stored value is older than it. A personal value
     whose subject is masked or whose expiry has passed is not restored.
   - Webhooks: nothing is sent unasked. The operator sends an endpoint's candidates once; a ledger keyed by
     endpoint and event makes a second run send nothing.
8. **The store's generator resumes from its log.** The replay hands the highest stored id to the generator,
   which continues above it. A highest id ahead of the clock is still used, however far: a clock set back
   to its factory date is the common cause, and order on the box matters more than a readable timestamp.
   More than five minutes ahead is logged as an error at each start. The box always starts.
9. **The store replays in commit order.** The start-up replay uses `read_committed`, so it folds what the
   store committed in the order it committed it.

## Configuration

None. The 24 hours and the five minutes are constants.

## Consequences accepted

- Reports follow arrival order. After a re-pushed gap, a day's channel and mix lines can differ from a fold
  in id order while its totals agree; the alert names the store, and a rebuild is the remedy.
- A re-pushed older custom value can replace a newer one. The alert names the store.
- A store whose clock was once ahead mints ids with that timestamp until the clock passes it.
- Once positions are on, a reader is not rolled back to a release from before this record.
- Three round trips per append in place of one, and a new index on the most-written table.
- A webhook receiver can be sent, once and by an operator, an event it already had, if its endpoint was
  far behind when that event arrived. The cloud keeps no record of what an endpoint was sent.
- The cloud's log is still not chained (ADR-0131). A position is an order of arrival and proves nothing.
