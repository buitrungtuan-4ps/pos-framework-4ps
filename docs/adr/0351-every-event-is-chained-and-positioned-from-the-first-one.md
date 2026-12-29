# ADR-0351 — Every event is chained and positioned from the first one a database holds

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Supersedes
[ADR-0349](0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md) decision 7, and the parts of
its decisions 1, 3 and 4 named below · Amends
[ADR-0131](0131-a-chained-event-log.md) (events from before the chain) and
[ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md) decision 2 · Relates to
[ADR-0350](0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md),
[ADR-0026](0026-port-shapes.md)

## Context

ADR-0131 let a store hold events with no chain, because stores existed before the chain did. ADR-0349
gave old rows of the cloud's log position 0, moved its readers while every position was 0, switched
positions on last, and repaired what the id cursor had skipped. No database that must be kept holds such
rows. Each of those branches is code and a test for data that will never exist.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the branches, unused | A second path through retention, the chain walk and every reader, never run in service |
| B | **Chain and position in the baseline; delete the branches** | Test databases are rebuilt (ADR-0350) |

**B.**

## Decision

1. **A store's event always has its link.** In the SQLite baseline `seq`, `prev_hash` and `hash` are
   `NOT NULL`, and `(store_id, seq)` is unique. An append that cannot stamp a link fails and its
   transaction with it. The index over events without a chain is gone.
2. **No count of events without a chain.** `ChainAnchor.unchained`, `ChainStatus::Intact.unchained`, the
   field `unchained` of `store.chain.anchored` and the cloud's column for it are removed. The event
   catalogue's snapshot is cut again at launch (ADR-0352 decision 2).
3. **An anchor without a link is a finding.** The cloud's audit reports an anchor event whose envelope
   carries no link as it reports any other inconsistency. It no longer passes as an old store.
   `EventEnvelope.chain` stays optional in the wire type: it is empty until the store commits the event,
   and never after.
4. **Retention deletes one kind of record.** It takes a prefix in `seq` order behind the checkpoint, as
   ADR-0145 decision 2 has it. The pass over records without a chain is removed.
5. **A position from the first row.** In the PostgreSQL baseline `events.position` is `NOT NULL` with no
   default, `store_log_heads` exists, and each reader's cursor table holds a position and an event id.
   An append takes its positions from the sequence under the store's head row, as ADR-0349 decision 2
   has it. This replaces "rows stored before this decision keep position 0" in ADR-0349 decision 1.
6. **Position 0 means one thing.** Only a row restored from an archive is stored at position 0. Every
   reader passed it before it was archived, and none reads it again.
7. **`read_committed` on the store is `seq` order and nothing else.** This replaces "with the records
   from before the chain first" in ADR-0349 decision 3.
8. **No staged switch.** Each reader moves to `LogPosition` in a pull request of its own. Positions are
   real from the pull request that adds the append, and `read` in id order stays, so a reader not yet
   moved reads as it does today. This replaces the last sentence of ADR-0349 decision 4.
9. **No repair.** ADR-0349 decision 7 is withdrawn with everything it needed: the dry run, the candidate
   query, the second feed of invoices, the rebuild that refuses an archived month, the conditional
   restore of custom values, and the webhook ledger. The rollup reset route stays as it is today.
10. **What stands in ADR-0349.** Decisions 2, 5, 6, 8 and 9, the port and its fifth contract clause, and
    every consequence except the one about rolling a reader back.

## Configuration

None.

## Consequences accepted

- A store database or a cloud database from before this record is refused at start (ADR-0350).
- `pos-proto` and `pos-ports` lose a field each, before either is published.
- An event that reaches the cloud without a link is stored, as nothing is refused at ingest, and its
  store's next anchor shows the gap.
- If an id cursor is ever found to have skipped an event after launch, the remedy is a new record.
  None is built in advance.
