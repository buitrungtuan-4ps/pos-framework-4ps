---
kind: added
upgrade_note: Migration 0124 adds the `qr_sold_out` table (additive). No event, payload or protocol version changes.
---
- **The cloud keeps what each store's till has sold out.** Ingest records every
  `inventory.item.sold_out` and `inventory.item.restored` per store and item, the newest by the
  store's log position, in a table every replica reads (ADR-0316 decision 1). The guest's QR menu
  reads it in the next change.
