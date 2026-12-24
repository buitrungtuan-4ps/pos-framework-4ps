---
kind: added
upgrade_note: The edge's `GET /api/menu` gains optional `kind` and `combo_component_void` on an item, and `GET /api/orders/live` and `GET /api/orders/kitchen` gain `menu_item_id` on every line and optional `component_shares` on a combo line; all additive, so an older till reads these routes as before.
---
- **A till can see that an item is a combo and what each dish of a combo line is worth.** The
  edge's menu read now says `kind: ITEM_KIND_COMBO` on a combo and the rule that applies to
  voiding one of its dishes, resolved from the combo's own setting and the store's
  (`combo_component_void`). The live and kitchen reads name each line's item (`menu_item_id`) and
  list a combo line's dishes still on it with their share of the line's total now
  (`component_shares`), in the order `POST /api/lines/{id}/components/void` counts
  `component_index` in (ADR-0295).
