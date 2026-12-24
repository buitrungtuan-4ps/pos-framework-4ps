---
kind: added
upgrade_note: The edge's `GET /api/menu` gains optional `kind` and `combo_component_void` on an item, and `GET /api/orders/live` and `GET /api/orders/kitchen` gain optional `component_shares` on a line; all additive and left out for a plain item and line, so an older till reads both routes as before.
---
- **A till can see that an item is a combo and what each dish of a combo line is worth.** The
  edge's menu read now says `kind: ITEM_KIND_COMBO` on a combo and the rule that applies to
  voiding one of its dishes, resolved from the combo's own setting and the store's
  (`combo_component_void`). The live and kitchen reads list a combo line's dishes still on it with
  their share of the line's total now (`component_shares`), in the order
  `POST /api/lines/{id}/components/void` counts `component_index` in (ADR-0295).
