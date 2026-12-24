---
kind: changed
---
- **The cloud stores a batch of a store's events in one database statement.** Before, it wrote
  two rows per event, each in its own statement. Under steady paced load on a 4-vCPU test box,
  ingest went from about 2,700 events/s to more than 7,000 events/s, and the slowest 1% of batches
  went from 177 ms to about 60 ms. Nothing changes for stores or the API.
