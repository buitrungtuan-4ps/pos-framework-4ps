-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0110 — what each integration connection last did
-- ([ADR-0270](../../../../docs/adr/0270-each-integration-shows-its-health-and-can-be-tested.md)).
--
-- One row per run: a console test, a vendor's webhook reaching the connection, or the cloud
-- answering the vendor. The console reads a connection's health from its newest runs.
--
--   * `run_seq`      — the insert order, so two runs in one millisecond keep theirs.
--   * `run_time_ms`  — when, in Unix milliseconds.
--   * `kind`         — `INTEGRATION_RUN_TEST`, `_WEBHOOK_IN` or `_ANSWER_OUT`.
--   * `outcome`      — `INTEGRATION_RUN_OK` or `INTEGRATION_RUN_ERROR`.
--   * `reason`       — for an error, one `INTEGRATION_REASON_*` token.
--
-- NO SECRET, VALUE, BODY OR PERSONAL DATA: a run holds tokens and a time only.
--
-- RETENTION: the newest 20 runs of each connection; the cloud deletes older ones on each insert.
-- A deleted connection takes its runs with it (the foreign key cascades).
--
-- Tenant-scoped under RLS like the rest. Forward-only and additive, applied idempotently on every
-- boot (ADR-0017).

CREATE TABLE IF NOT EXISTS integration_runs (
    tenant_id     text      NOT NULL,
    connection_id text      NOT NULL,
    run_seq       bigserial NOT NULL,
    run_time_ms   bigint    NOT NULL,
    kind          text      NOT NULL,
    outcome       text      NOT NULL,
    reason        text,
    PRIMARY KEY (tenant_id, connection_id, run_seq),
    FOREIGN KEY (tenant_id, connection_id)
        REFERENCES integration_connections (tenant_id, entity_id) ON DELETE CASCADE
);

ALTER TABLE integration_runs ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS integration_runs_tenant_isolation ON integration_runs;
CREATE POLICY integration_runs_tenant_isolation ON integration_runs
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, DELETE ON integration_runs TO app_tenant;
GRANT USAGE ON SEQUENCE integration_runs_run_seq_seq TO app_tenant;
