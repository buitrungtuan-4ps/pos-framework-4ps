---
kind: fixed
---
- **The guest's table-QR page asks and prices combos and options as the store does.** A combo's
  dishes now show and add the price the set gives them (often nothing) instead of each dish's own
  price, so a 99,000 ₫ lunch set no longer reads as 213,000 ₫; each item's own choice counts and
  option prices apply, a pick-one slot is a radio group, preselected options start chosen, and a
  group stops taking boxes at its maximum. A dish a combo offers that is also sold on its own stays
  on the menu, and an item outside its weekly sale hours shows as sold out instead of being refused
  when the order is sent. `GET /v1/qr/menu` gains `standalone`, `combo` and `modifier_rules` on each
  item (additive).
