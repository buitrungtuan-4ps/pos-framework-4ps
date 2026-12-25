-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0130 — what staff have done with each guest's QR order, for the guest's order status
-- ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
-- decision 2).
--
-- A read model of events the log already holds: `sales.order.opened` on the `QR` channel with a
-- table starts a row; a staff confirmation, a refusal (its reason code), the guest's lines joining
-- the table's order, and a line going to the kitchen update it, each the first time only. Times
-- are the store's `event_time`, in Unix milliseconds. Ids only: no name, note or person. The
-- operational records sweep deletes rows unchanged for `operational_retention_days` (ADR-0282).
-- Additive; forward-only and idempotent on every boot (ADR-0017).
CREATE TABLE IF NOT EXISTS qr_order_progress (
    tenant_id       text   NOT NULL,
    store_id        text   NOT NULL,
    order_id        text   NOT NULL,
    confirmed_ms    bigint,
    refused_reason  text,
    sent_ms         bigint,
    joined_order_id text,
    joined_ms       bigint,
    updated_ms      bigint NOT NULL,
    PRIMARY KEY (tenant_id, store_id, order_id)
);
-- A fire on the table's order finds the guest orders that joined it without a scan.
CREATE INDEX IF NOT EXISTS qr_order_progress_joined
    ON qr_order_progress (tenant_id, store_id, joined_order_id)
    WHERE joined_order_id IS NOT NULL;
-- The retention sweep deletes by age without a scan.
CREATE INDEX IF NOT EXISTS qr_order_progress_updated ON qr_order_progress (updated_ms);

ALTER TABLE qr_order_progress ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS qr_order_progress_tenant_isolation ON qr_order_progress;
CREATE POLICY qr_order_progress_tenant_isolation ON qr_order_progress
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON qr_order_progress TO app_tenant;
