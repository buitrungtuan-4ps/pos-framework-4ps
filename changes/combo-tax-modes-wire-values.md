---
kind: added
upgrade_note: Additive protocol change. `pos-proto` gains the wire enums `ComboTaxMode` (`COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE`, `COMBO_TAX_MODE_COMBO_ITEM_RATE`) and `ComboComponentVoid` for ADR-0295; nothing sends them yet, and a reader that does not know a value treats it as unspecified.
---
- **A combo's price can be split over its components by standalone price.** `pos-core` gains
  the allocation ADR-0295 uses for a combo's tax and cost: an exact integer split, remainder to
  the dearest component, with a discount split by the same weights. Nothing calls it yet; the
  catalog and the till take it up in the following changes. (#1658)
