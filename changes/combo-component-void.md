---
kind: added
upgrade_note: Additive event and route. New event `sales.order_line.component_voided` (`order_id`, `order_line_id`, `menu_item_id`, `modifier_group_id`, `quantity`, `amount_delta`, `reason_code_id`, `was_fired`), new edge route `POST /api/lines/{id}/components/void` and act `sales.line.void_component`, and a new refusal `COMBO_COMPONENT_VOID_REFUSED`. No new permission: it takes the line void's. Nothing changes for a store until it sets `locale.combo_component_void` (or a combo's own) to `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT`; the default stays `REFUSE`.
---
- **One dish can come off a combo.** Where a store or a combo sets
  `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT`, voiding one component takes exactly its share
  off the combo's price and tax and leaves every other share as it was, with the same reason and
  approval a line void takes; the dish is no longer made or printed, and voiding the last one
  voids the line (ADR-0295 decision 9). Under the default, `REFUSE`, the till is told to void the
  whole combo.
