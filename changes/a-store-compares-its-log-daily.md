---
kind: added
upgrade_note: A store database gains the table event_days, in the baseline. A store database from before it is not opened (ADR-0350).
---
- **A store compares its log with POS Cloud's once a day, and sends again what the cloud lost.** At a quiet
  moment it sends a count of events and the last chain hash for each business day. For a day that differs it
  sends again the events the cloud lacks, slowly enough not to hold up its own sales. Until now an event the
  cloud lost after acknowledging it never came back (ADR-0381).
