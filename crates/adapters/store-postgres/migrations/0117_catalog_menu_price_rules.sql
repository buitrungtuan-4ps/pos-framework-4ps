-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0117 — a channel's prices derive from one base
-- ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)).
--
-- One row per (menu, channel): the channel's prices follow the base channel's typed prices on the
-- menu (and every menu that inherits it), plus an amount or a share in basis points, rounded half
-- up to `rounding_step` minor units. A price typed on a placement for the channel overrides it.
-- Integer minor units; never a float. Tenant-scoped like the rest of the catalog.
--
-- Forward-only and additive, applied idempotently on every boot (ADR-0017).

CREATE TABLE IF NOT EXISTS catalog_menu_price_rules (
    tenant_id          text    NOT NULL,
    menu_id            text    NOT NULL,
    sales_channel      text    NOT NULL,
    base_sales_channel text    NOT NULL,
    adjust_mode        text    NOT NULL DEFAULT 'PRICE_ADJUST_MODE_UNSPECIFIED',
    amount             bigint,
    bps                integer,
    rounding_step      bigint  NOT NULL DEFAULT 0,
    PRIMARY KEY (menu_id, sales_channel),
    CONSTRAINT catalog_menu_price_rules_mode CHECK (
        adjust_mode IN ('PRICE_ADJUST_MODE_UNSPECIFIED', 'PRICE_ADJUST_MODE_NONE',
                        'PRICE_ADJUST_MODE_PLUS_AMOUNT', 'PRICE_ADJUST_MODE_PLUS_PERCENT')),
    CONSTRAINT catalog_menu_price_rules_step CHECK (rounding_step >= 0),
    CONSTRAINT catalog_menu_price_rules_base CHECK (base_sales_channel <> sales_channel)
);
CREATE INDEX IF NOT EXISTS catalog_menu_price_rules_by_tenant
    ON catalog_menu_price_rules (tenant_id);

ALTER TABLE catalog_menu_price_rules ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS catalog_menu_price_rules_tenant_isolation ON catalog_menu_price_rules;
CREATE POLICY catalog_menu_price_rules_tenant_isolation ON catalog_menu_price_rules
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON catalog_menu_price_rules TO app_tenant;
