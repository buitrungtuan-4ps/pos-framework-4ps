---
kind: added
---
- **A store can keep the key a device sent with a request, and what it was answered** (ADR-0354). `RequestLedger`,
  the twenty-fourth port, writes a key with the act it was sent for. No request carries one yet.
