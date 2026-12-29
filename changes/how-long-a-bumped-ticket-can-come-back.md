---
kind: added
upgrade_note: "New setting `kitchen.recall_seconds`, 0 to 300 seconds, default 60. The store server's live reads and the `kitchen.ticket.bumped` frame gain an optional `bumped_time`, and `GET /api/floor` gains `recall_seconds`. A bump of lines already bumped no longer writes an event."
---
- **A store can say how long a ticket the kitchen marked done can be brought back**, in the console's Settings
  under Kitchen: a minute unless changed, five at most, and `0` for never.
