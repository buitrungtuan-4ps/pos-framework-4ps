---
kind: fixed
upgrade_note: "The cloud's schema gains the table `rollup_folded` (ADR-0384)."
---
- **A sale that is sent to the cloud again is counted once.** If the cloud loses events and the store sends
  them again, the reports keep the figures they had (ADR-0384).
