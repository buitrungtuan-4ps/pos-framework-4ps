# `store-postgres`

**Layer** `adapter` · **Owners** @maintainers-cloud

## What it is

The cloud's `EventStore` over PostgreSQL, and the tables behind every other cloud store (configuration, people, devices, catalogue, rollups, API keys …). Hand-written SQL over `tokio-postgres` and `deadpool`. The event log is partitioned monthly and tenant-isolated by row-level security. A write transaction dropped before its `COMMIT` or `ROLLBACK` succeeds closes its connection rather than returning it to the pool, so the pool checks a connection it hands out with an empty query and never ends a transaction on it.

## Owns

- `EventStore` (`PostgresStore`)
- One store type per cloud area, `Postgres…`
- The cloud's migrations

## Depends on / used by

- **Depends on** (workspace crates): `pos-ports`, `pos-proto`; in tests, `pos-contract-tests`.
- **Used by** (workspace crates): `pos-cloud`, `pos-cloud-api`, `pos-cloud-catalog`, `pos-cloud-config`, `pos-cloud-devices`, `pos-cloud-floor`, `pos-cloud-inventory`, `pos-cloud-people`, `pos-cloud-reports`.

## Entry points

- `src/store.rs`: `PostgresStore`
- `src/<area>.rs`: one cloud store per file
- `migrations/`: numbered SQL migrations, additive only

## Rules

- [ADR-0008](../../../docs/adr/0008-postgres-partitioning.md) · [ADR-0016](../../../docs/adr/0016-postgres-access.md) · [ADR-0017](../../../docs/adr/0017-migrations.md) · [ADR-0022](../../../docs/adr/0022-events-partition-strategy.md)

## How to test

```bash
cargo test -p store-postgres
DATABASE_URL=… cargo test -p store-postgres --features integration -- --test-threads=1
```

A new migration is a numbered file in `migrations/` and one `migration!("<stem>")` line at the end of
`MIGRATIONS` in `src/migrations.rs`, which `PostgresStore::migrate` applies in order. The
`migration_wiring_tests` in `src/store.rs` hold the list to the directory: every file once, nothing else, in number
order. This replaces the one-`batch_execute`-per-migration runner and its size exemption of
2026-10-15 (`docs/metrics/pilot-2026-10.md` finding 4 measured it at 347 lines).

`tests/integration.rs` runs every store against one shared database, which its cases truncate between
them. `tests/migrate.rs` holds `PostgresStore::migrate` to the files in `migrations/`: each of its
cases creates a database of its own and drops it afterwards, so the role in `DATABASE_URL` must be
allowed to create databases.
