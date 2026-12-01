---
kind: added
upgrade_note: "The revenue and X/Z reports' `by_item` entries add `sold_qty_milli` and `sold_value` (ADR-0261), additive and left out while zero; a day folded before them reads none sold until the rollup is reset."
---
- **The console's product mix shows ordered and sold (ADR-0261).** "Ordered" ("Đã gọi") counts
  every item as ordered, voided bills included, as before; "Sold" ("Đã bán") beside it counts the
  items of bills that were paid and not voided, so it agrees with revenue.
