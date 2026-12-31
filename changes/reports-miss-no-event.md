---
kind: fixed
upgrade_note: "`store_log_heads` gains `last_position` and `rollup_kept` gains `update_time` (ADR-0384)."
---
- **The reports miss no event a store sends late.** An archived store's last sales are counted, a month is not
  moved to the archive before its events are counted, and the void of an old bill that arrives after it takes
  the bill back out (ADR-0384).
