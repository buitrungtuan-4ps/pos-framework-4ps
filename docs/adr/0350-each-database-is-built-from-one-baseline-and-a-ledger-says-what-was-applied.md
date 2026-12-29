# ADR-0350 — Each database is built from one baseline, and a ledger says what was applied

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Supersedes the runner and the gate of
[ADR-0017](0017-migrations.md) · Relates to
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0131](0131-a-chained-event-log.md)

## Context

Nothing runs in production. The cloud's schema is 133 files, and the cloud runs every one of them at
every start, because PostgreSQL keeps no record of what was applied. Each file is therefore written to be
run again, and each start takes a lock on most tables, which a node of the previous release feels while
two releases run side by side. The store's schema is 18 files with a version table. Both carry columns
and rows that exist only because test data once existed.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the files, add a ledger | Keeps every shape that served only old data, and 133 files to read |
| B | A migration framework | ADR-0017's reasons stand; none enforces additive-only |
| C | **One baseline file per tier, a ledger with checksums, numbered files after it** | Databases built before it are rebuilt, which is allowed until launch |

**C.**

## Decision

1. **One baseline per tier.** `migrations/0001_baseline.sql` in `store-postgres` and in `store-sqlite`
   builds the whole schema on an empty database. Every later change is a numbered file after it.
2. **A ledger.** `schema_ledger` holds one row per applied file: its number, its name, the SHA-256 of the
   file as built into the binary, and the time. A file and its row commit in one transaction.
3. **A start reads before it writes.** The cloud takes the boot lock of ADR-0309 decision 5, the only
   lock, then reads the ledger. The store's single writer does the same without a lock.
   - An empty database: the baseline and every later file are applied.
   - A ledger behind the binary: the missing files are applied in order.
   - A ledger level with the binary: nothing is written. A start costs one read.
   - A ledger ahead of the binary: the binary starts. Files only add, so a release rolled back, or the
     older of two nodes, runs on the newer schema.
4. **A database from before the baseline is refused.** Tables without a `schema_ledger`, or the old
   `schema_migrations` table, stop the start before any statement runs. The message names this record
   and says to empty the database and start again. Nothing is converted.
5. **A checksum that differs is refused in the cloud.** The message names the file. On a store it is
   logged as an error at each start and the store trades: a fault in a record never closes a shop.
6. **The baseline is produced by a tool and proven by a test.** For PostgreSQL it is the schema dump of
   a PostgreSQL 16 database built by the old files, with the tenant role's creation written in front
   and one comment per table. For SQLite it is written from the replayed database's own schema. In the
   pull request that adds each baseline the old files are still present, and a test builds one database
   from each and holds them equal: columns in order with full types, defaults, constraints, indexes,
   sequences, partitions and their keys, policies and row-security flags, functions, triggers, grants
   on tables, sequences and functions, the tenant role's attributes, and every row. For PostgreSQL the
   two schema dumps are also compared as text. The old files are deleted in the next pull request.
7. **Rows.** A row an old file wrote only to mark a one-time change of existing data is not in the
   baseline, and the test names each such row as an expected difference. Nothing else may differ.
8. **Editable until launch, frozen from it.** Before launch a design correction edits the baseline, and
   no numbered file follows it; decision 5 then refuses a test database built from the earlier text,
   and it is rebuilt. Launch adds the file `migrations/FROZEN` in each tier. From then the baseline is
   immutable like every file, and the marker cannot be removed.
9. **`cargo xtask migrations`.**
   - With `FROZEN`: a file on the base branch may not change; numbers are contiguous; `DROP TABLE`,
     `DROP COLUMN` and `RENAME` need the reviewed marker line, as before.
   - Always: a file contains no transaction control and no `CREATE INDEX CONCURRENTLY`, since it runs
     once inside a transaction; the list the runner embeds equals the directory.
   - Without `FROZEN`: a numbered file after the baseline is refused.
10. **What the old files said.** The baseline keeps, above each table, what the table is for and the
    record that decided it, in at most three lines. How the table came to its shape is not kept. The old
    files stay reachable at the tag `schema-replay-final`. An older record that names a file by number
    names it at that tag, and is not edited. Code comments that cite a file by number cite the table.

## Configuration

None.

## Consequences accepted

- The test cloud and the test stores are emptied and installed again, once at the baseline and again
  at each baseline edit before launch.
- From launch, a store that was offline for weeks applies the files it missed, as ADR-0017 intended.
- The baseline pull request is thousands of lines. It is reviewed by its test, not by reading it.
- A dump is specific to PostgreSQL 16. The cloud already requires it.
- The equality test exists for one pull request per tier. After it, the baseline is the definition.
