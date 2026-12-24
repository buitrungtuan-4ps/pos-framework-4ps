---
kind: added
upgrade_note: "Each line of the fire answers (`POST /api/lines/{id}/fire`, `/api/orders/{id}/fire`, `/api/orders/{id}/fire/{course_id}`) gains an optional `order_check_print`, present only when the store binds an order check; with no such binding nothing new prints and the answers are unchanged."
---
- **An order check prints for the pass where the store binds one** (ADR-0297). A binding of
  `sales.order_line.fired` and the order check prints one slip per order for every fire: the
  order's table and short reference, then each fired line under its station's name, with no
  prices, at the till's printer, a named station (with its backup) or a named printer. With no
  binding a store prints exactly as before.
