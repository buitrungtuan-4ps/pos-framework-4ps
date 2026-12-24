---
kind: changed
---
- **The cloud stores a batch of a store's events in one database statement.** Before, it wrote
  two rows per event, each in its own statement. On a 4-vCPU test box the most it ingested went
  from about 9,600 to about 34,000 events/s, and database CPU per event fell by about two thirds.
  On a box short of CPU, where the old path could not keep up with 3,500 events/s, the new one
  holds 7,000. Nothing changes for stores or the API.
