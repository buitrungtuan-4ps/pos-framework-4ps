---
kind: added
upgrade_note: "The revenue and X/Z reports' `by_item` entries add `sold_qty_milli` and `sold_value` (ADR-0261), additive and left out while zero; a day folded before them reads none sold until the rollup is reset."
---
- **The product mix counts what was sold beside what was ordered (ADR-0261).** The ordered figures
  count every item as ordered, voided bills included, as before; the new sold figures count the
  items of bills that were paid and not voided, so they agree with revenue.
