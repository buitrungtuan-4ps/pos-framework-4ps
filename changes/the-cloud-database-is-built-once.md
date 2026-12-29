---
kind: changed
---
- **The cloud's database is built from one file, and a start no longer rebuilds it.** A cloud that is up to date
  reads one table when it starts and changes nothing, so a second node starts without holding up the first.
  **A cloud database from an earlier release is refused with a message: empty it and install again.** Nothing
  in it is converted. (ADR-0350)
