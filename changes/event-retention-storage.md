---
kind: added
upgrade_note: Migration 0124 adds three empty tables to the cloud database, `event_retention_policies`, `event_archive_runs` and `event_archive_holds` (ADR-0308). Nothing reads a policy until the archive job is enabled, and no default is set, so nothing is archived or deleted on upgrade.
---
- **The cloud's database can hold how long events stay hot and what was archived.** One policy
  row per scope (the cell, a country, a tenant, or a tenant in a country) carries the months
  events stay in PostgreSQL and the months an archive is kept, both empty by default. The archive
  ledger also keeps each archived month's highest receipt number, so a replacement till never
  reuses one.
