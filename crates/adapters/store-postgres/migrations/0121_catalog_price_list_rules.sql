-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0121 — a delivery app may sell from its own price list
-- ([ADR-0300](../../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
-- decision 2).
--
-- A channel price rule (0117) may name a price list under its channel: its key becomes
-- (menu, channel, price list), `''` standing for the channel's own rule, so every rule stored before
-- keeps its meaning. Additive; forward-only and idempotent on every boot (ADR-0017).

ALTER TABLE catalog_menu_price_rules
    ADD COLUMN IF NOT EXISTS price_list_code text NOT NULL DEFAULT '';

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint
        WHERE conname = 'catalog_menu_price_rules_pkey'
          AND conrelid = 'catalog_menu_price_rules'::regclass
          AND array_length(conkey, 1) = 3
    ) THEN
        ALTER TABLE catalog_menu_price_rules DROP CONSTRAINT IF EXISTS catalog_menu_price_rules_pkey;
        ALTER TABLE catalog_menu_price_rules
            ADD CONSTRAINT catalog_menu_price_rules_pkey
            PRIMARY KEY (menu_id, sales_channel, price_list_code);
    END IF;
END
$$;
