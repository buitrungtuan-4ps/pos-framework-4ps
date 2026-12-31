---
kind: added
upgrade_note: "Continuous backup is off until `deploy/recovery/install.sh` has run once on the server, with an rclone `crypt` remote in `deploy/secrets/backup.env`; until then the console shows a new alert. PostgreSQL restarts once with this release: its log archive was never writable, and nothing is archived now until that script has run. A test database must be built again: the baseline gains two tables."
---
- **A lost cloud server loses minutes instead of a day, and comes back with one command** (ADR-0388).
  `deploy/recovery/` sends the database's log to an encrypted second place each minute and the whole
  database each day, reads both back before it deletes anything, recovers onto an empty server to the
  newest minute or to a chosen time, and proves it with a drill each week.
