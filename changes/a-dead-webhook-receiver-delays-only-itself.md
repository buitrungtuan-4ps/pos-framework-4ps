---
kind: fixed
---
- **A webhook receiver that does not answer delays only its own deliveries.** Each receiver's host is now
  worked beside the others, for at most half a minute a round, and its remaining endpoints go first in the next.
  Every delivery is signed with the time it is sent, so a late one is no longer refused as old.
