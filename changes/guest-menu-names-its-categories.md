---
kind: added
upgrade_note: "`GET /v1/qr/menu` gains `categories` (the QR channel's top-level display categories from the published layout, in display order, each `display_category_id` and `name`) and an optional `display_category_id` on each item. Additive: nothing is removed or renamed, an older guest page ignores both, and the protocol version does not change (ADR-0328)."
---
- **The guest menu says which category each dish is in.** `GET /v1/qr/menu` answers the QR
  channel's display categories in the order the catalogue lays them out, and each dish's category,
  so the guest page can group the menu under category chips. A store that lays out no categories
  answers an empty list.
