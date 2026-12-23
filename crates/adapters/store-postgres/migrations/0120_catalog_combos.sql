-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0120 — combos
-- ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
-- decision 6, [ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
--
--   * `catalog_items.kind`: `ITEM_KIND_UNSPECIFIED` (a standard item, every existing row) or
--     `ITEM_KIND_COMBO`, whose option groups are its slots.
--   * `catalog_items.combo_tax_mode` and `catalog_items.combo_component_void`: a combo's own
--     override of the store's `locale` settings; null for none, which every existing row reads as.
--   * `catalog_modifier_group_options.allocation_price`: what one of the option weighs when a
--     combo's price is split, for an item with no standalone price on a channel; minor units,
--     above zero, null for none.
--
-- 0118 is reserved for the grants table (ADR-0294 slice 4b); migrations apply in list order and a
-- gap is harmless. Not personal data. Forward-only and additive, applied idempotently on every boot
-- (ADR-0017).

ALTER TABLE catalog_items ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'ITEM_KIND_UNSPECIFIED';
ALTER TABLE catalog_items ADD COLUMN IF NOT EXISTS combo_tax_mode text;
ALTER TABLE catalog_items ADD COLUMN IF NOT EXISTS combo_component_void text;
ALTER TABLE catalog_modifier_group_options ADD COLUMN IF NOT EXISTS allocation_price bigint;
ALTER TABLE catalog_modifier_group_options
    DROP CONSTRAINT IF EXISTS catalog_modifier_group_options_allocation_price;
ALTER TABLE catalog_modifier_group_options ADD CONSTRAINT catalog_modifier_group_options_allocation_price
    CHECK (allocation_price IS NULL OR allocation_price > 0);
ALTER TABLE catalog_items DROP CONSTRAINT IF EXISTS catalog_items_kind;
ALTER TABLE catalog_items ADD CONSTRAINT catalog_items_kind
    CHECK (kind IN ('ITEM_KIND_UNSPECIFIED', 'ITEM_KIND_COMBO'));
ALTER TABLE catalog_items DROP CONSTRAINT IF EXISTS catalog_items_combo_tax_mode;
ALTER TABLE catalog_items ADD CONSTRAINT catalog_items_combo_tax_mode CHECK (
    combo_tax_mode IS NULL OR combo_tax_mode IN ('COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE',
                                                 'COMBO_TAX_MODE_COMBO_ITEM_RATE'));
ALTER TABLE catalog_items DROP CONSTRAINT IF EXISTS catalog_items_combo_component_void;
ALTER TABLE catalog_items ADD CONSTRAINT catalog_items_combo_component_void CHECK (
    combo_component_void IS NULL OR combo_component_void IN (
        'COMBO_COMPONENT_VOID_REFUSE', 'COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT'));
