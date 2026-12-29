---
kind: changed
upgrade_note: `PUT /admin/config/retention` answers `409` and writes nothing. Write the setting `retention.event_log_days` with `PUT /admin/settings`. A write or a clear that lowers it at any store needs `notice_confirmed`.
---
- **How long a store keeps its events is a setting** (ADR-0374), `retention.event_log_days`, for every store, a
  brand, a country, a store group or one store. Lowering it lets stores delete events for good, so it is confirmed,
  with the number of stores it reaches, and the change history records both. A rollback leaves it as it is.
