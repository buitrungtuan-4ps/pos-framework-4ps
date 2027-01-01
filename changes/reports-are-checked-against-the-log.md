---
kind: added
upgrade_note: "`rollup_days` gains three columns and the table `rollup_differences` is new (ADR-0385). `POST /admin/stores/{store_id}/reports/check` and the alert kind `reports_differ` are additive."
---
- **Each closed day's figures are worked out again from the events and compared.** A day that is not equal
  raises a critical alert with the store, the day and the figures. HQ can ask for a check at any time
  (ADR-0385).
