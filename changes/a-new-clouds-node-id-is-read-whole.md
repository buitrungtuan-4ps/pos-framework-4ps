---
kind: fixed
---
- **A new cloud's object store is always found** by `bootstrap.sh`, and `doctor.sh` no longer now and then misses
  that Caddy runs: both read an answer whole before they search it.
