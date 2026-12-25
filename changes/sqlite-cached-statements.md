---
kind: changed
---
- **A sale costs the store PC less CPU to record.** The edge reuses the SQLite statements every sale
  runs instead of compiling them again for each event: a sale's commit takes about a sixth less time
  and CPU, measured.
