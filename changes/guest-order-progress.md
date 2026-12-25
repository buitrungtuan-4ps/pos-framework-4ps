---
kind: added
upgrade_note: Migration 0126 adds the `qr_order_progress` table (additive). The daily operational records sweep also deletes guest QR order progress unchanged for `operational_retention_days` (default 90). No event, payload or protocol version changes.
---
- **The cloud keeps what staff did with each guest's QR order** (ADR-0317 decision 2): opened,
  confirmed, refused with its reason code, joined to the table's order, sent to the kitchen, from
  events the store already ships. Ids and times only. The guest's order status reads it in the
  next change.
