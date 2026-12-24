---
kind: changed
---
- **A dish taken off before the kitchen saw it leaves the order.** The till no longer shows it
  struck through as "Đã hủy", which read like a void. It disappears at once on the till that
  removed it and on every other till, and `GET /api/orders/live` leaves it out, so a till that
  reloads does not bring it back. A void still shows struck through with its reason (ADR-0263).
