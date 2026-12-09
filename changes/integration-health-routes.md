---
kind: added
upgrade_note: Migration 0110 adds the `integration_runs` table (the newest 20 runs per connection, no personal data), and the admin API gains `GET /admin/integrations/health` and `POST /admin/integrations/connections/{connection_id}/test` (ADR-0270). Both are additive.
---
- **The cloud knows whether each integration works.** It keeps the newest 20 runs of each
  connection: each console test, each vendor webhook it received, OK or an error with its reason.
  `GET /admin/integrations/health` answers each connection's status (OK, error, not configured or
  not run yet) with its last run and last error. `POST /admin/integrations/connections/{id}/test`
  checks what the cloud holds for a connection, opens its secrets without showing them, and tries
  the vendor's address once with no credential (ADR-0270).
