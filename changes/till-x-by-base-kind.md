---
kind: added
upgrade_note: "The till's X lines (`channels[]`) add `base_order_type` and `base_order_type_names` (ADR-0261), additive."
---
- **The till's X groups sales by base kind (ADR-0261).** After "by channel" and "by order type" the
  X screen sums each base kind's lines, "Mang về (gộp)" for take-away, pick-up and drive-through,
  to the same bills and sales.
