---
kind: added
upgrade_note: "The revenue and X/Z reports' `by_channel` lines add `base_order_type` (ADR-0261), additive; a day folded before it reads it empty until the rollup is reset."
---
- **The console's X/Z groups sales by base kind (ADR-0261).** After "by channel" and "by type" a
  third table sums each base kind's lines, so "Take-away (all)" ("Mang về (gộp)") is take-away,
  pick-up and drive-through together, to the same bills and sales.
