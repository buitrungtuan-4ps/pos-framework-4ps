---
kind: added
---
- **The cloud keeps the order in which a store's events arrived.** Each event takes a position when it is
  stored, one append per store at a time, so an event that arrives late with an earlier id can be found.
  Nothing reads the position yet.
