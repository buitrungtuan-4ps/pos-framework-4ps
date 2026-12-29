---
kind: fixed
---
- **A payment that takes longer than a minute is no longer shown as refused.** The store server stops answering
  a request after a minute and still finishes it. The till now keeps such an act as unanswered and reads what
  came of it, as it does when the connection drops, so nobody takes the same money again.
