---
kind: fixed
---
- **An e-invoice symbol keeps its sequence however long it goes unused.** The store server used to know a
  symbol's last number only from its event log, which is cleared after the retention days. The clearing now
  keeps the last number. (ADR-0347)
