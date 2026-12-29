---
kind: changed
---
- **A request to the store server that takes money or creates something must carry an `idempotency-key`**
  (ADR-0354). Without one it is refused with `IDEMPOTENCY_KEY_REQUIRED`. Every till sends one already. The store
  server forgets a key and its answer after a day.
