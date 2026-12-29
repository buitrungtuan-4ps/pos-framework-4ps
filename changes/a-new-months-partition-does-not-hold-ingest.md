---
kind: fixed
---
- **Making next month's table for events no longer holds up the stores' events.** While a long read of the log
  was running, such as a backup, the cloud waited for it with every arriving event queued behind. It now gives
  up after `lock_timeout_ms` under `[event_archive]` (5 seconds) and tries again at the next run, months before
  the table is needed.
