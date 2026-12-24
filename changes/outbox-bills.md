---
kind: changed
upgrade_note: The `EventStore` port gains `outbox_depth_of(store_id, event_type)` (ADR-0264); an out-of-tree adapter must implement it and pass the new contract case. `store-sqlite` migration 0017 adds `outbox.event_type` with an index and fills it from the waiting envelopes once, so an upgrade with a deep outbox takes a little longer. `GET /api/sync` gains `outbox_bills` (additive).
---
- **The till counts what waits to be sent in bills.** The status bar says "N hóa đơn chờ gửi" (the
  settled bills the central server has not received) instead of a count of events, and "Đang gửi…"
  while only other changes wait.
