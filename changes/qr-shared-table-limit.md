---
kind: added
upgrade_note: Migration 0125 adds the `qr_table_counts` table (additive). A deployment that runs more than one `pos_cloud` replica sets `table_limit = "shared"` under `[guest_qr]` in `cloud.toml`; the default, `"process"`, keeps today's behaviour.
---
- **A QR table's order and read limits can be shared by every cloud replica** (ADR-0317). With
  `[guest_qr] table_limit = "shared"` the counters live in PostgreSQL as a sliding-window
  estimate, so a table gets its limit once whichever replica answers; the default keeps the exact
  in-memory window of one replica.
