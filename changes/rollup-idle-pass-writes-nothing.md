---
kind: changed
---
- **The cloud no longer rewrites a store's dashboard rollup when no new sales came in.** The rollup
  projector visits every store every 30 seconds. For a store with no new events since the last
  pass, it now skips the database write. Under measurement, that made such a pass about three times
  faster for a store with a month of history. Dashboards show the same figures.
