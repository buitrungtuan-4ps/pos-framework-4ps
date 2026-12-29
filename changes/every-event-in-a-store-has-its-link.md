---
kind: changed
---
- **Every event a store keeps is in its tamper-evident chain, from the first one.** The store's database
  refuses an event without its link or at a position already taken, and a missing first event is reported
  as a gap.
