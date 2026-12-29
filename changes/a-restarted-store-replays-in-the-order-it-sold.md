---
kind: fixed
---
- **A restarted store server replays its log in the order it was written.** It replayed in the order of the
  events' ids, which differs when the clock was set back during trading.
