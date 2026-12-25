---
kind: added
---
- **The arithmetic for a discount entered as a rate** (ADR-0314). `pos_core::discount` turns a rate
  into the amount it takes off what is left of a bill, rounded by the store's mode with no floating
  point, and the `billing` node gains `discount_rate_rounding` and `discount_entry`.
  `billing.discount.applied` gains an optional `rate` beside its `amount` (additive: schema version
  and protocol version unchanged). Nothing at the till changes yet.
