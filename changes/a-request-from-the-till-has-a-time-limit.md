---
kind: fixed
---
- **A till no longer waits for minutes on a store server that is gone.** Every request has a time limit: 10
  seconds for a read, 25 for a change and 65 for an activation code; a card is waited for as long as the store sets. After it the till treats the
  request as unanswered: a payment says *Checking with the store server…* and is looked up, instead of
  staying on *Taking payment…*. A change or a print the store server itself gave up answering is now also
  treated as unanswered rather than refused.
