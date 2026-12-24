---
kind: security
---
- **POS Console has a Keys screen for the Owner.** Under the technical data group (beside Configuration), it lists the
  deployment's keys in `cloud.toml` by key-register number and fingerprint (never a value), how each
  is kept and how it is rotated, with the host command where one exists (`GET /admin/keys`, Owner
  only; ADR-0280).
