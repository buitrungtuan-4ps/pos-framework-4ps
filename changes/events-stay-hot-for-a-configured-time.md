---
kind: added
upgrade_note: From this release the cloud creates each month's `events` partition ahead of need (this month and the next two by default; `[event_archive] partitions_ahead = 0` turns that off), as ADR-0022 always intended. A month whose rows already sit in `events_default` stays there. Archiving stays off until `[event_archive] enabled = true`, an `[artifacts]` object store, and a `hot_months` value in `event_retention_policies` are all set (ADR-0308). Nothing is deleted unless an `archive_keep_months` value is set. The job reports its health as `event_archive`.
---
- **Events can move out of the cloud database after a configured time, and come back.** A month
  leaves PostgreSQL only when every store has passed its hot months, which are set per cell,
  country, tenant, or tenant in a country, and its till's own log window. It is first written to the
  object store as gzip JSON Lines with a checked manifest. An archive is deleted only where a keep
  period is set. `pos-cloud events restore <YYYY-MM> <hold-until>` brings a month back and keeps it
  hot until that date. Legal periods per country are left to legal to set. None is built in.
