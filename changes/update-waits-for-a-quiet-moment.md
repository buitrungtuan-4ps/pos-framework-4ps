---
kind: changed
upgrade_note: "A store installs an update when nobody is being served, in the two hours after its business day turns, when its server starts, or after a day's wait, whichever comes first, and no longer within ten minutes of the rollout reaching it."
---
- **An update no longer restarts a store server during service.** It waits until no order is open and
  nothing was sold or paid for fifteen minutes. A store that is never that quiet takes it in the two
  hours after its business day turns (its cutoff hour), when its server is next started, or a day
  after it was first put off. A card being taken always finishes first.
  A version that failed its own test is still put back at once.
