---
kind: added
upgrade_note: New default: resolved alerts and expired console sessions older than 90 days are now deleted daily. Set operational_retention_days (7 to 3650) in cloud.toml to keep them longer or shorter. Container log caps can be set with LOG_MAX_SIZE and LOG_MAX_FILES in .env (defaults unchanged, 10m and 3).
---
- **Operational records are kept for a configured time.** A daily sweep deletes alerts resolved,
  and console sessions expired, more than `operational_retention_days` ago (default 90); the
  container log caps become `LOG_MAX_SIZE` and `LOG_MAX_FILES` (ADR-0282).
