# ADR-0305 — The rollup is kept in rows by day and by bill, and projected concurrently

**Status** Accepted 2026-12-25 under the owner's decisions 1-B and 2-A of round 3 · **Owner**
@maintainers-cloud · **Date** 2026-12-25 · Supersedes the storage shape of
[ADR-0036](0036-materialised-rollups.md) (one `jsonb` blob per store) · Amends
[ADR-0184](0184-a-settled-bill-is-voided-whole-not-refunded.md) (second amendment: how long a day
keeps its settled bills) · Relates to [ADR-0017](0017-migrations.md),
[ADR-0179](0179-cells-the-directory-and-the-front-door.md), [ADR-0081](0081-reports-and-analytics.md)

## Context

The projector keeps each store's whole rollup in one `jsonb` row (`rollups.state`): the cursor,
every day's figures, and the records later events need, among them every bill the store ever
settled (`KeptBills`, ADR-0184). Every 30 s it visits each active store in turn, loads that row,
folds the new events and writes it back. Measured on PostgreSQL 16 for one store at 500 bills a
day (round-2 capacity study): 11 MB after 30 days, and 130–470 ms per pass even when nothing new
arrived, almost all of it the load. For 1,000 stores that is 100–200 s per pass against a 30 s
interval, and the row keeps growing by about 131 KB a day.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep the blob; keep only N days of settled bills in it | Smallest change | Every pass still loads the whole blob; still sequential; changes report results |
| B. Skip idle stores with a cursor column, keep the blob | Idle stores are cheap | A busy store still loads megabytes per pass; growth unbounded |
| C. **Rows keyed by store and day, settled bills and orders in rows of their own, the cursor in its own column, stores projected concurrently** | A pass reads and writes only what its events touch; idle stores cost one small read; reads query a date range | Three tables, a working-set loader, a migration |

Option **C** (owner decisions 1-B and 2-A).

## Decision

1. **Three tables, additive.** `rollup_heads` holds one row per store: the `cursor` in its own
   column and the small open state (`head`: devices, open shifts' floats and drawers, handovers,
   payments waiting for a settle, open bills and orders), each bounded as today. `rollup_days` holds
   one row per `(store, business_date)`, with the day's activity, revenue, cash and vendor figures
   as columns. `rollup_kept` holds one row per settled bill (`kind = bill`: what its void takes
   back) and per order (`kind = order`: its lines), keyed by id, with the `business_date` it
   belongs to. The `rollups` table stays as it is; nothing is dropped or renamed.
2. **A pass reads only what its events can touch.** The projector reads the cursor column, then
   the events after it; a store with none costs that and nothing else. Otherwise it loads the head,
   the kept rows whose ids the new events name (with the orders of the open bills they name), and
   the day rows of every business date those events and rows carry. It folds them with the same
   fold functions as before, unchanged, and writes back only the rows that changed, with the new
   cursor, in one transaction. A fold that creates a row which exists but was not loaded makes the
   write conflict; the pass is then redone with all the store's rows loaded, and logged. So the
   rows equal what folding the whole log gives, as ADR-0036 requires; a test holds the two equal
   over the existing fixtures, at several page sizes.
3. **Settled bills and orders are kept for `rollup_kept_days` business days** (`cloud.toml`,
   default 7, from 1 to 366), counted back from the store's newest rolled-up business date, not the
   wall clock, so a store catching up after days offline keeps them. After a pass that folded
   events, older kept rows are deleted. This replaces, for these records only, the 4,096-entry caps
   of the in-memory maps (which still bound one pass's working set) and the "kept forever" of
   `KeptBills`. The till voids a settled bill only on its business date or in its shift (ADR-0184
   decision 7), so the default covers every void a till can make; a void of a bill older than the
   window changes no figure, as a void of a bill the rollup never saw does today.
4. **Stores are projected concurrently**, at most `projector_concurrency` at a time (`cloud.toml`,
   default 8, from 1 to 64), every `projector_interval_secs` as before. One store's failure is
   still logged and skipped.
5. **Reads query rows.** A window read selects the day rows in range, newest first, up to the
   window's limit; an X/Z report reads the newest day and one row; the device roster reads the head.
6. **Migration by reading the blob once.** A store with no `rollup_heads` row has its `rollups`
   blob, if any, split into rows on its first pass, and is then projected from rows; the blob is not
   read again. A store never projected since (an archived one) is read from its blob.

## Consequences accepted

- A busy store's pass costs what its new events touch, not its history; an idle store's pass is
  one primary-key read of a text column. Day rows are a few kilobytes; kept rows are not loaded
  unless named.
- Report results are unchanged for the same events, except where a 4,096-entry cap used to drop a
  settled bill or an order before its correction arrived: those are now kept for the configured
  days instead, so the sold, channel and vendor figures and the revenue figures of a void agree.
- `rollup_kept_days` and `projector_concurrency` are per deployment. A cell serves one country
  (ADR-0179), so a country that needs other values sets them in its cell's `cloud.toml`; there is no
  per-store level for the cloud's own processing, and none is added here.
- Concurrency overlaps database round trips on one task; the folds themselves stay on one thread.
- The old `rollups` rows stay on disk until a later record removes the table.
