---
kind: added
upgrade_note: "`alert_backup_behind` in `cloud.toml` (default `true`) turns the new alert off where a provider keeps the database."
---
- **The console says when the cloud's backups fall behind, or were never set up** (ADR-0388): the alert
  names what is wrong, and goes by itself once it is right.
