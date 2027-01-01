---
kind: added
upgrade_note: "The baseline schema changed: `store_liveness` gains `country_report` and `country_reported_at`, so a test cloud is emptied and built again (deploy runbook, \"Emptying a test cloud\"). A store server's heartbeat gains `country`."
---
- **HQ is told of a store whose release lacks its country's rules** (ADR-0390). The store sells on, and the console
  shows the alert "POS Store Server lacks the store's country" until the store server is updated. A country is not
  published to a store whose release has no rules for it.
