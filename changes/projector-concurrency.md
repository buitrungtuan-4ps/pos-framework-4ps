---
kind: changed
upgrade_note: "New `[projector]` table in cloud.toml: `concurrency` (default 8, from 1 to 64) is how many stores a projector pass works on at once, and `kept_days` (default 7, from 1 to 366) is how many business days each store's settled bills and orders are kept for a later void. Kept rows older than that are deleted after each pass that folds events."
---
- **The rollup projector works on several stores at once, and keeps settled bills for a set
  number of days.** A void after payment of a bill older than `kept_days` business days no longer
  changes the dashboard; the till already refuses one outside the bill's own business date or
  shift (ADR-0305).
