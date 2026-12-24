-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0116 — option groups carry their rules on the link
-- ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
--
--   * `catalog_modifier_groups` gains the group's own data: `pricing_mode` (how its choices add up:
--     SUM, MAX, AVERAGE_ROUND_UP), `split` (each choice is 1/N of one item, half-and-half),
--     `kitchen_only` (preset notes, printed for the kitchen) and `name_translations`.
--   * `catalog_modifier_group_options` — one row per option: the master item it offers and only what
--     belongs to that link (price mode and amount, preselected, maximum quantity, order).
--   * `catalog_modifier_group_assignments` — one row per item the group is attached to, with that
--     item's overrides of the group's rule (null = the group's own), its order on the item, and
--     per-option price/preselected overrides as a small JSON list.
--
-- The legacy `member_item_ids` and `attached_item_ids` columns are still written, in option and
-- assignment order, so a cloud binary rolled back reads the same groups. A group with no option rows
-- is read from those columns, exactly as before. Amounts are integer minor units of the channel's
-- currency; never a float. Tenant-scoped exactly like the rest of the catalog.
--
-- Forward-only and additive, applied idempotently on every boot (ADR-0017).

ALTER TABLE catalog_modifier_groups
    ADD COLUMN IF NOT EXISTS pricing_mode text NOT NULL DEFAULT 'GROUP_PRICING_MODE_UNSPECIFIED';
ALTER TABLE catalog_modifier_groups ADD COLUMN IF NOT EXISTS split boolean NOT NULL DEFAULT false;
ALTER TABLE catalog_modifier_groups
    ADD COLUMN IF NOT EXISTS kitchen_only boolean NOT NULL DEFAULT false;
ALTER TABLE catalog_modifier_groups
    ADD COLUMN IF NOT EXISTS name_translations jsonb NOT NULL DEFAULT '{}'::jsonb;
ALTER TABLE catalog_modifier_groups DROP CONSTRAINT IF EXISTS catalog_modifier_groups_pricing_mode;
ALTER TABLE catalog_modifier_groups ADD CONSTRAINT catalog_modifier_groups_pricing_mode CHECK (
    pricing_mode IN ('GROUP_PRICING_MODE_UNSPECIFIED', 'GROUP_PRICING_MODE_SUM',
                     'GROUP_PRICING_MODE_MAX', 'GROUP_PRICING_MODE_AVERAGE_ROUND_UP'));

CREATE TABLE IF NOT EXISTS catalog_modifier_group_options (
    tenant_id         text    NOT NULL,
    modifier_group_id text    NOT NULL,
    menu_item_id      text    NOT NULL,
    price_mode        text    NOT NULL DEFAULT 'OPTION_PRICE_MODE_UNSPECIFIED',
    price_amount      bigint,
    price_bps         integer,
    preselected       boolean NOT NULL DEFAULT false,
    max_quantity      integer NOT NULL DEFAULT 1,
    sort              integer NOT NULL DEFAULT 0,
    PRIMARY KEY (modifier_group_id, menu_item_id),
    CONSTRAINT catalog_modifier_group_options_quantity CHECK (max_quantity BETWEEN 1 AND 99),
    CONSTRAINT catalog_modifier_group_options_price_mode CHECK (
        price_mode IN ('OPTION_PRICE_MODE_UNSPECIFIED', 'OPTION_PRICE_MODE_INHERIT',
                       'OPTION_PRICE_MODE_FIXED', 'OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT',
                       'OPTION_PRICE_MODE_ITEM_PLUS_PERCENT', 'OPTION_PRICE_MODE_FREE'))
);
CREATE INDEX IF NOT EXISTS catalog_modifier_group_options_by_tenant
    ON catalog_modifier_group_options (tenant_id);

ALTER TABLE catalog_modifier_group_options ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS catalog_modifier_group_options_tenant_isolation
    ON catalog_modifier_group_options;
CREATE POLICY catalog_modifier_group_options_tenant_isolation ON catalog_modifier_group_options
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON catalog_modifier_group_options TO app_tenant;

CREATE TABLE IF NOT EXISTS catalog_modifier_group_assignments (
    tenant_id         text    NOT NULL,
    modifier_group_id text    NOT NULL,
    menu_item_id      text    NOT NULL,
    min_select        integer,
    max_select        integer,
    sort              integer NOT NULL DEFAULT 0,
    option_overrides  jsonb   NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (modifier_group_id, menu_item_id)
);
CREATE INDEX IF NOT EXISTS catalog_modifier_group_assignments_by_tenant
    ON catalog_modifier_group_assignments (tenant_id);

ALTER TABLE catalog_modifier_group_assignments ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS catalog_modifier_group_assignments_tenant_isolation
    ON catalog_modifier_group_assignments;
CREATE POLICY catalog_modifier_group_assignments_tenant_isolation
    ON catalog_modifier_group_assignments
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON catalog_modifier_group_assignments TO app_tenant;
