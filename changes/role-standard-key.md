---
kind: added
---
- **A role names the standard role it comes from.** `GET /admin/roles` and
  `GET /admin/roles/{role_id}` carry `standard_role` on each role, the token of the standard role it
  was seeded as (`STANDARD_ROLE_STORE_MANAGER`, …), read from its id, so a renamed preset keeps it;
  a role HQ made carries null. People's role table shows the standard role as a badge beside the
  role's name (ADR-0294 decision 1).
