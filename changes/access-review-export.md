---
kind: added
---
- **The console exports an access review.** POS Console's Admins screen has **Export access
  review**: a dated CSV of each admin's role, the permissions it grants, last sign-in and last
  recorded change, and the pending invitations (`GET /admin/access-review`, JSON or `?format=csv`,
  for Owner and Admin). Each export is audited; the file holds names and emails, so keep it under
  your records rule (ADR-0285).
