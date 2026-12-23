---
kind: added
upgrade_note: Migration 0120 (additive) adds `catalog_items.kind` (default `ITEM_KIND_UNSPECIFIED`), `catalog_items.combo_tax_mode` and `catalog_items.combo_component_void` (nullable), and `catalog_modifier_group_options.allocation_price` (nullable, above zero). New settings `locale.combo_tax_mode` (default `COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE`) and `locale.combo_component_void` (default `COMBO_COMPONENT_VOID_REFUSE`) with no country preset, so no store changes. The menu wire gains `MenuEntry.kind`, `combo_tax_mode`, `combo_component_void` and `MenuModifierAssignment.allocation_weights`, all additive and left out at their defaults, so a menu with no combo compiles byte-identical; a menu with a combo is published only to a store on release 0.15.0 or later.
---
- **POS Console can author a combo.** An item can be set to `ITEM_KIND_COMBO` on
  `POST`/`PATCH /admin/catalog/items`, its option groups then being its slots, with its own
  `combo_tax_mode` and `combo_component_void` above the store's new `locale` settings of those
  names (ADR-0295). An option may carry an `allocation_price` for an item with no standalone price.
  The compiler gives each slot option of a combo its allocation weight per channel and makes an
  unpriced option free, and a publish is refused `422` naming the combo, the slot, the item and
  the channel where an option has no weight. An override on an item that is not a combo is
  refused `422 COMBO_OVERRIDE_WITHOUT_COMBO`.
