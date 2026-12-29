---
kind: added
---
- **A cell can be given a size.** `CELL_SIZE=small`, `a` or `b` when `bootstrap.sh` runs sets the memory, CPU
  and PostgreSQL settings for a few dozen, about 300 or about 1,000 stores, and later runs keep it. Until now
  every cell had the small one, and a growing one met its container limits before its hardware's.
