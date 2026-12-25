-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0125 — how long events stay hot, what was archived, and what was brought back
-- ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)).
--
-- `event_retention_policies`: a row per scope. Both keys empty is the cell, a country alone is that
-- country, a tenant alone is that tenant, both is the tenant in that country. Each value is optional:
-- an empty value has no say, and a store takes the longest value among the rows that apply to it.
-- With no row, nothing is archived and nothing is deleted. The bounds are the ADR's.
--
-- `event_archive_runs`: one row per store-month written to the object store and verified, the
-- ledger restore and deletion read, and the floor `highest_receipt_number` keeps after a month has
-- left PostgreSQL (ADR-0149).
--
-- `event_archive_holds`: a month restored and kept hot until `hold_until`.
--
-- Cell-operator tables, read and written by the trusted pool-owner connection across tenants, like
-- `store_liveness`. Additive; forward-only and idempotent on every boot (ADR-0017).

CREATE TABLE IF NOT EXISTS event_retention_policies (
    tenant_id           text,
    country_code        text CHECK (country_code IS NULL OR country_code ~ '^[A-Z]{2}$'),
    hot_months          integer CHECK (hot_months IS NULL OR hot_months BETWEEN 1 AND 240),
    archive_keep_months integer
        CHECK (archive_keep_months IS NULL OR archive_keep_months BETWEEN 1 AND 1200),
    updated_time_ms     bigint NOT NULL,
    updated_by          text   NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS event_retention_policies_scope
    ON event_retention_policies (coalesce(tenant_id, ''), coalesce(country_code, ''));

CREATE TABLE IF NOT EXISTS event_archive_runs (
    run_id             text   PRIMARY KEY,
    tenant_id          text   NOT NULL,
    store_id           text   NOT NULL,
    month              date   NOT NULL CHECK (extract(day FROM month) = 1),
    events             bigint NOT NULL,
    parts              integer NOT NULL,
    manifest_key       text   NOT NULL,
    max_receipt_number bigint,
    archived_time_ms   bigint NOT NULL,
    deleted_time_ms    bigint
);
CREATE INDEX IF NOT EXISTS event_archive_runs_store_month
    ON event_archive_runs (store_id, month);

CREATE TABLE IF NOT EXISTS event_archive_holds (
    month             date   PRIMARY KEY CHECK (extract(day FROM month) = 1),
    hold_until        date   NOT NULL,
    restored_time_ms  bigint NOT NULL
);
