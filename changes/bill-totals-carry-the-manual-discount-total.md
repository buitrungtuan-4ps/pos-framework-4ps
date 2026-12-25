---
kind: added
---
- **The bill totals answer carries `manual_discount_total`** (ADR-0325). Every discount, comp and
  fee-waive answer and every table, order and bill check read now sends what the bill's
  person-given discounts come to, so a till can show how much of the person's discount ceiling is
  left on that bill: `discount_ceiling` less this figure, never below zero. `GET /api/session`'s
  `discount_ceiling` keeps its shape and now reads as the most a bill's discounts may come to.
  Additive; older tills ignore the field.
