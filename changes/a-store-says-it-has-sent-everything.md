---
kind: added
upgrade_note: "The heartbeat and the event batch may carry `all_sent` (ADR-0385), additive. `store_liveness` gains `all_sent_until`, `all_sent_event_id` and `all_sent_position`."
---
- **The cloud knows up to when a store has sent everything.** The store says so on each heartbeat and on each
  batch of events that empties what it had waiting, so that a report can say how complete it is (ADR-0385).
