-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0125 — what each store's till has sold out, for the guest's QR menu
-- ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
-- decision 1).
--
-- A read model of two events the log already holds, `inventory.item.sold_out` and
-- `inventory.item.restored`: one row per store and item, holding the newest mark and the key that
-- ordered it (the envelope's `chain_seq`, then `event_time` in Unix milliseconds, then `event_id`),
-- so a batch delivered again never undoes a newer mark. Ingest writes it after its commit and the
-- guest menu reads one store's rows. It carries no personal data. Rows are bounded by the store's
-- menu. Additive; forward-only and idempotent on every boot (ADR-0017).
CREATE TABLE IF NOT EXISTS qr_sold_out (
    tenant_id     text        NOT NULL,
    store_id      text        NOT NULL,
    menu_item_id  text        NOT NULL,
    sold_out      boolean     NOT NULL,
    chain_seq     bigint,
    event_time_ms bigint      NOT NULL,
    event_id      text        NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, store_id, menu_item_id)
);

ALTER TABLE qr_sold_out ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS qr_sold_out_tenant_isolation ON qr_sold_out;
CREATE POLICY qr_sold_out_tenant_isolation ON qr_sold_out
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE ON qr_sold_out TO app_tenant;
