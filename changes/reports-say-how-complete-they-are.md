---
kind: added
upgrade_note: "Each report export gains the columns `reported_until` and `complete` at its end. `GET /admin/reports/coverage` is new, and `GET /v1/stores/{store_id}/rollups/daily` answers with the headers `report-complete` and `reported-until-ms` (ADR-0385), additive."
---
- **A report says how complete it is.** It gives the time up to which every store in it has reported, and
  names each store that is behind, offline or short of events, so that a figure that misses a store is never
  taken for the whole (ADR-0385).
