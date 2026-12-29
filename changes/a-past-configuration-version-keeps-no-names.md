---
kind: changed
---
- **A past configuration version keeps no staff names, codes or PINs** (ADR-0362). Publishing a store's
  configuration leaves each person in the version before it as their id. A rollback still takes staff from the
  records as they are now, and a store that was behind is sent its whole staff list.
