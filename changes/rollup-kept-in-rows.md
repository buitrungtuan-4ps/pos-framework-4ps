---
kind: changed
upgrade_note: Migration 0124 adds the tables rollup_heads, rollup_days and rollup_kept. On its first pass after the upgrade, the projector reads each store's old rollup blob once and splits it into rows; the rollups table is left in place and is no longer written. Reports read the same figures as before.
---
- **The dashboard rollup is kept in rows by day and by bill.** A projector pass now reads a store's
  cursor alone when nothing new arrived, and otherwise only the day rows and the bills its new
  events touch, instead of the store's whole history in one blob. Report figures are unchanged
  (ADR-0305).
