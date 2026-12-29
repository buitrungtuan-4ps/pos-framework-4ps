---
kind: changed
upgrade_note: The daily sweep of `operational_retention_days` (90 unless set) now also deletes queued guest, partner and delivery orders. Ask your data protection contact whether 90 days suits you.
---
- **The cloud keeps no copy of an order once its store has answered.** Its lines and notes go with the answer,
  and the row goes after `operational_retention_days`. An order still waiting by then was served by nobody: it
  is removed too, and a new alert names the store.
