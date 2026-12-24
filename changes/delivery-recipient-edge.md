---
kind: added
upgrade_note: The `counter` node gains `delivery_recipient` (default `DELIVERY_RECIPIENT_OFF`, set to on only with a recorded confirmation) and `delivery_recipient_retention_days` (default 30, 1 to 365), and the edge adds `GET` and `POST /api/orders/{id}/recipient` and `delivery_recipient` on `GET /api/menu` (ADR-0265). All additive; no store changes until HQ turns it on, which a production store does only after the owner confirms the DPIA and the legal review.
---
- **A delivery order can keep its recipient on the store.** Where a store turns
  `counter.delivery_recipient` on, the edge keeps a delivery order's recipient (name, phone and
  address) in its own subject store under the order's id. The recipient is never in an event, a
  log, a ticket or the cloud, and it is masked after the store's
  `delivery_recipient_retention_days` (30 by default). The setting is off by default. A production
  store turns it on only after the owner confirms the DPIA and the legal review.
