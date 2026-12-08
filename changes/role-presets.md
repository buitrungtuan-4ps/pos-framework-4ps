---
kind: added
upgrade_note: A tenant created from now on names two starting roles differently, "HQ" (was "Owner" / "Chủ sở hữu") and "Store manager" / "Quản lý cửa hàng" (was "Manager" / "Quản lý"). Roles that exist are never renamed. New route POST /admin/role-presets needs console.people.manage; no default value, migration or protocol changes.
---
- **HQ adds the role presets a tenant lacks.** People has **Thêm vai trò mẫu**: HQ, Quản lý cửa
  hàng, Giám sát, Thu ngân, Phục vụ and Bếp, each granting the permission catalogue's defaults, added
  once through `POST /admin/role-presets` and then edited like any role. A name another role already
  has is skipped. The role list says which permission groups a role covers instead of a count, and
  the role editor names each group (ADR-0266).
