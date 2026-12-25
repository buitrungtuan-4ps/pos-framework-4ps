---
kind: added
---
- **The till shows each person their own discount limit** (ADR-0313). `GET /api/session` now sends
  `discount_ceiling`, the most one discount may take off before it needs a manager, as money in the
  store's currency (zero where the person's roles set none). The discount panel shows "Your limit:
  20,000₫ per discount", and where the store enforces each person's own permissions it asks for the
  manager before sending an amount above it, instead of after a refusal.
