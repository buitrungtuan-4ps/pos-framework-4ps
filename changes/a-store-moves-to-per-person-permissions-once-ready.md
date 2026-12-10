---
kind: changed
upgrade_note: "`permissions.enforced` is deprecated (ADR-0272). It stays in the register and on the `permissions` node, and the edge reads it as before, but `PUT` and `DELETE /admin/settings` now refuse it with `WRITTEN_THROUGH_ITS_ROUTE`. Write it with `POST /admin/stores/{store_id}/permissions/enforce` (refused with `PERMISSIONS_NOT_READY` until the store is ready) or `POST /admin/stores/{store_id}/permissions/pause`, both needing `console.people.manage`. `GET /admin/stores/{store_id}/permissions/readiness` gains `uncovered`, `without_approver` and `ready`. No store's value changes on upgrade."
---
- **A store moves to checking each person's permissions only once it is ready** (ADR-0272). The
  cloud refuses to move a store while somebody there holds no role, an everyday act is held by no
  role, or an act held with approval has nobody to approve it. A recorded pause is the way back,
  and the switch is no longer an ordinary setting anyone can turn off.
