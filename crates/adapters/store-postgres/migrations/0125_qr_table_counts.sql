-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0125 — each QR table's order and read counters, shared by every cloud replica
-- ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
-- decision 6). Used only where `cloud.toml` says `[guest_qr] table_limit = "shared"`.
--
-- One row per store, table and budget (`orders` or `reads`), holding the window length it counts
-- in, when its current window began (a multiple of the length since the epoch, in Unix
-- milliseconds) and the counts of the current and the previous window, from which the cloud
-- reads the sliding-window estimate. Rows are bounded by the tables printed: two per table. It
-- carries no personal data. Additive; forward-only and idempotent on every boot (ADR-0017).
CREATE TABLE IF NOT EXISTS qr_table_counts (
    tenant_id        text    NOT NULL,
    store_id         text    NOT NULL,
    table_id         text    NOT NULL,
    budget           text    NOT NULL,
    window_ms        bigint  NOT NULL,
    current_start_ms bigint  NOT NULL,
    current_count    integer NOT NULL,
    previous_count   integer NOT NULL,
    PRIMARY KEY (tenant_id, store_id, table_id, budget)
);

ALTER TABLE qr_table_counts ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS qr_table_counts_tenant_isolation ON qr_table_counts;
CREATE POLICY qr_table_counts_tenant_isolation ON qr_table_counts
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE ON qr_table_counts TO app_tenant;
