---
kind: security
---
- **A forged vendor webhook no longer spends the real vendor's budget.** `POST /connectors/…/orders`
  is now throttled per client address (100 a second) before its signature is checked, and a
  connection's 20 a second is charged only once the signature verifies, so anyone who knows a
  connection's URL can no longer delay its orders (security finding V1, ADR-0283).
