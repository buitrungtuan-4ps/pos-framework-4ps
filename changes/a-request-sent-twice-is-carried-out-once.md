---
kind: added
---
- **A request a till sends twice can be carried out once** (ADR-0354). A request to the store server may carry an
  `idempotency-key`. The same request sent again with it gets the first one's answer; nothing is charged, printed
  or opened a second time. Requests without a key behave as before.
