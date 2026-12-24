---
kind: added
---
- **The till asks an item's options as the console set them.** Each option shows its own price
  for the channel and the item, preselected options start chosen, an option can be taken several
  times (×2, with −), an option's own groups open under it (a lemonade's ice), halves read "½" and
  say how they are charged, preset notes say they are for the kitchen, and Add shows what the line
  comes to. `GET /api/menu` now carries each group's `options`, `pricing_mode`, `split` and
  `kitchen_only`, and each item's `standalone` and `modifier_assignments` (ADR-0291).
