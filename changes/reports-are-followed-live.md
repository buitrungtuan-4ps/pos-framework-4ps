---
kind: added
upgrade_note: "`GET /admin/reports/live` is new (ADR-0385), additive. A reverse proxy in front of the console must not buffer it."
---
- **An open console hears which stores' reports changed**, over one held connection that carries no figure
  (ADR-0385).
