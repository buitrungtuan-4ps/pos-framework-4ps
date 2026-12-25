-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0124 — the rollup kept in rows by day and by bill
-- ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)).
--
-- `rollups` (0002) holds each store's whole rollup as one jsonb blob, loaded and saved on every
-- projector pass. These three tables hold the same rollup in rows, so a pass reads and writes only
-- what its new events touch:
--
-- - `rollup_heads`: one row per store, the projector's cursor in its own column (a pass with no new
--   events reads only it) and the small open state the folds carry between events.
-- - `rollup_days`: one row per (store, business date), each report's figures in its own column; a
--   column is NULL where that report has nothing on the day.
-- - `rollup_kept`: one row per settled bill (`BILL`) and per order (`ORDER`) a later event may still
--   correct, with the business date it belongs to, which is what the retention sweep deletes by.
--
-- `rollups` is left as it is: a store's blob is read once, to fill these rows. Additive; forward-only
-- and idempotent on every boot (ADR-0017). The same tenant-isolation posture as `rollups`.

CREATE TABLE IF NOT EXISTS rollup_heads (
    tenant_id       text        NOT NULL,
    store_id        text        NOT NULL,
    cursor_event_id text,
    head            jsonb       NOT NULL,
    update_time     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, store_id)
);

CREATE TABLE IF NOT EXISTS rollup_days (
    tenant_id     text  NOT NULL,
    store_id      text  NOT NULL,
    business_date date  NOT NULL,
    activity      jsonb,
    revenue       jsonb,
    cash          jsonb,
    vendors       jsonb,
    PRIMARY KEY (tenant_id, store_id, business_date)
);

CREATE TABLE IF NOT EXISTS rollup_kept (
    tenant_id     text  NOT NULL,
    store_id      text  NOT NULL,
    kind          text  NOT NULL,
    kept_id       text  NOT NULL,
    business_date date  NOT NULL,
    value         jsonb NOT NULL,
    PRIMARY KEY (tenant_id, store_id, kind, kept_id)
);

ALTER TABLE rollup_kept DROP CONSTRAINT IF EXISTS rollup_kept_kind_known;
ALTER TABLE rollup_kept
    ADD CONSTRAINT rollup_kept_kind_known CHECK (kind IN ('BILL', 'ORDER'));

-- The retention sweep deletes a store's kept rows older than a business date.
CREATE INDEX IF NOT EXISTS rollup_kept_by_business_date
    ON rollup_kept (tenant_id, store_id, business_date);

ALTER TABLE rollup_heads ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS rollup_heads_tenant_isolation ON rollup_heads;
CREATE POLICY rollup_heads_tenant_isolation ON rollup_heads
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT ON rollup_heads TO app_tenant;

ALTER TABLE rollup_days ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS rollup_days_tenant_isolation ON rollup_days;
CREATE POLICY rollup_days_tenant_isolation ON rollup_days
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT ON rollup_days TO app_tenant;

ALTER TABLE rollup_kept ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS rollup_kept_tenant_isolation ON rollup_kept;
CREATE POLICY rollup_kept_tenant_isolation ON rollup_kept
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT ON rollup_kept TO app_tenant;
