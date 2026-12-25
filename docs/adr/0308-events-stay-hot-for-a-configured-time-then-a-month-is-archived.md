# ADR-0308 — Events stay hot for a configured time, then a month is archived, and nothing is deleted unless configured

**Status** Accepted 2026-12-25 under the owner's decision 5 ("configurable, not hardcoded") ·
**Owner** @maintainers-cloud · **Date** 2026-12-25 · Amends [ADR-0022](0022-events-partition-strategy.md)
(retention *detaches and archives* a month rather than dropping it) · Relates to
[ADR-0035](0035-retention-and-pii-masking.md), [ADR-0145](0145-the-edge-keeps-events-until-synced-and-n-days-old.md),
[ADR-0149](0149-a-replacement-box-numbers-above-what-the-cloud-has-seen.md),
[ADR-0179](0179-cells-the-directory-and-the-front-door.md),
[ADR-0296](0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md),
[ADR-0307](0307-the-cloud-keeps-no-outbox.md)

## Context

At 1,000 stores the cloud's `events` table grows by about 1 TB a month (1,152 bytes an event,
30 M events a day, round-2 capacity work). Nothing removes anything, and several pieces are missing:

- **No monthly partition is ever created.** ADR-0022 says a scheduled step creates each month's
  partition ahead of need. `PostgresStore::ensure_partition` exists, but nothing in `pos-cloud`
  calls it, so every event lands in `events_default`. A month cannot be detached while it sits
  there.
- **ADR-0022's "retention drops whole partitions" never says how long.** How long the books must
  be kept is a legal question per country: Vietnam, Japan, India and any later market. A guessed
  number in code would be wrong somewhere.
- **The settings register has no country level.** ADR-0160 settings are store, store group, brand
  and tenant. No store runs event retention, and the edge never reads it.

The log holds no personal data: events carry a `subject_id`, and `pos_proto::pii` makes a name in a
payload a compile error. So keeping events longer costs storage, not privacy. Personal data ages
out through ADR-0035's masking, whatever happens here.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Drop a partition after N months, with N fixed in code | Simplest | Hardcodes a legal value, and nothing can be restored |
| B. One period in `cloud.toml` per cell | Configurable per cell | Not per tenant. A process file is not where legal values are reviewed, and changing it needs a restart |
| C. **A policy table in the cell's database at cell, country, tenant and tenant-and-country scope, and a job that archives a month to the object store and deletes only where a keep period is configured** | Per country and tenant. Off until a value is set. Restorable | A new table, a job, and an authoring route still to come |

**C.**

## Decision

1. **Two values, both unset by default.**
   - `hot_months` (1–240): how many whole months after a business month ends its events stay in
     PostgreSQL.
   - `archive_keep_months` (1–1200): how long, after the month ends, its archive stays in the
     object store.

   Each is a row in `event_retention_policies`. A row has an optional `tenant_id` and an optional
   `country_code`, so there are four scopes: the cell (both empty), a country, a tenant, and a
   tenant in one country. They are not ADR-0160 settings, for ADR-0296's reason: no store runs
   them.
2. **For a store, every row that applies counts, and the longest value wins.** A store's rows are
   its cell's, its country's (from the store's published `locale.country_code`, as in ADR-0296
   decision 6), its tenant's, and its tenant-and-country row. A narrower scope can lengthen a wider
   one and never shorten it, so a tenant cannot go under a country's legal minimum by mistake. Where
   no row sets a value, nothing is archived and nothing is deleted. This is the missing country
   level, built for this one cloud-side policy. The settings register stays as it is.
3. **The cloud keeps monthly partitions.** Every interval it creates the current month's partition
   and the next `partitions_ahead` months' (default 2; `0` turns it off), as ADR-0022 intended. It
   skips a month that already has rows in `events_default`, because PostgreSQL would refuse that
   partition. Such a month is archived from the default partition by range.
4. **The archive job** runs only with `[event_archive] enabled = true` and an `[artifacts]` object
   store configured. It is off by default. It takes months oldest first. A month is archived only
   when, for **every** registered store, the resolved `hot_months` has passed and so has the store's
   own edge log window (ADR-0145 `event_log_days`, 90 unless published). The second condition means
   a store's reconciliation never re-sends an archived event. For a month it:
   1. detaches `events_p_YYYY_MM` (with a lock timeout, so ingest is never held for long), so
      late events for that month fall into `events_default`;
   2. writes each store's events as gzip JSON Lines of the stored envelope text, in `event_id`
      order, at most `part_events` per part, under
      `events/v1/<tenant>/<store>/<YYYY-MM>/<run>/part-NNNN.jsonl.gz`, followed by a
      `manifest.json` with each part's event count and SHA-256;
   3. reads every part back and checks it against the manifest;
   4. records the run in `event_archive_runs`, which holds the counts, the manifest key and the
      store's highest archived receipt number;
   5. only then drops the detached table, or deletes exactly the exported keys from
      `events_default`.

   A crash at any step leaves the events in PostgreSQL. A detached table that is still present is
   picked up on the next run. Late events for an archived month are archived by a later run as
   another run of the same store-month.
5. **Deletion happens only where a keep period is configured.** For each archived store-month, if
   the store's resolved `archive_keep_months` has passed, the job deletes that run's objects and
   stamps `deleted_time_ms`. With no value at any scope, an archive is kept forever.
6. **Restore brings a month back hot.** `restore_month` reads every manifest of the month, checks
   each part, and appends the envelopes through `EventStore::append`, which is idempotent by
   `event_id`, into a re-created month partition. It also records a hold, `event_archive_holds`, so
   the job leaves that month hot until the date given. Archived months can also be queried in
   place: the parts are plain gzip JSON Lines, readable by tools such as DuckDB.
7. **Nothing that needs history loses it.** `highest_receipt_number` (ADR-0149) takes the greater
   of the hot log and `event_archive_runs`, so a replacement box never reuses a receipt number that
   was archived. A projection rebuilt from the log covers the hot window only. A longer rebuild
   restores months first.
8. **Legal periods are left to legal.** Candidates for the minimum time accounting records are
   kept, **all to be confirmed by legal, none of them a default**:
   - Vietnam: 10 years for accounting documents used directly for bookkeeping (Law on Accounting
     88/2015/QH13, art. 41).
   - Japan: 7 years for books and records, 10 where losses are carried forward (Corporation Tax
     Act).
   - India: 8 years for books of account (Companies Act 2013, s.128); GST records 72 months from
     the annual return's due date (CGST Act, s.36).

   Whether the event log is itself such a record is part of that question.

## Consequences accepted

- Nothing changes on upgrade until someone sets values and enables the job, apart from one thing:
  from the next month on, events land in monthly partitions.
- Restoring, and then re-archiving after the hold, writes the month to the object store a second
  time. Restore reads every run and is idempotent, so a duplicate costs storage only.
- The archive takes the cell's object store and residency (ADR-0179). A cell whose object store
  sits in another country needs the cross-border basis that `docs/data-residency.md` describes,
  although no personal data is in it.
- One follow-up: the console route that authors policies. It needs a permission (a new
  `console.retention.manage` or the existing `console.orgs.manage`), which is an owner decision and
  holds that pull request for a human reviewer. Until it lands, an operator writes rows with SQL, and
  the job reads them as they are.
- New dependency: `flate2` in `pos-cloud`. It is already in the lock through `pos-edge`, with its
  pure-Rust `miniz_oxide` backend, so no crate enters the graph.
- Additive migration: three tables. No event, `pos-proto`, protocol-version or permission change in
  this record's code.
