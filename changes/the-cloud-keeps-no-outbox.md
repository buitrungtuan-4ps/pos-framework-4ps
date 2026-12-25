---
kind: changed
upgrade_note: The cloud stops writing `event_outbox` (ADR-0307). The table and its rows stay; nothing has ever read them. To reclaim the space, an operator may run `TRUNCATE event_outbox;` on the cell's database at any time. It is not done automatically. No migration, protocol or permission change.
---
- **The cloud no longer writes a second copy of every event.** Each event it received was also
  written to an outbox table that nothing read, which was about 45% of the event log's disk and
  WAL. Only a store keeps an outbox now, because only a store sends its events on.
