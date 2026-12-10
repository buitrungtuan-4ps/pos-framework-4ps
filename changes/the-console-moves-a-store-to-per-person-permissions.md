---
kind: changed
---
- **The console moves a store to checking each person's permissions, and pauses it** (ADR-0272).
  The readiness panel says whether the store checks, lists what keeps it from being ready (people
  without a role, everyday acts nobody there may do, acts nobody there may approve) with a link to
  People, and offers **Bật kiểm tra quyền từng người** only once it is ready, or **Tạm dừng kiểm
  tra quyền** on a store that checks, each behind a confirmation. `permissions.enforced` is no
  longer edited as a setting, and the settings history offers no undo for it.
