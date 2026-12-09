---
kind: changed
upgrade_note: Role presets written from now on (a new tenant's starting roles, and those People's "Thêm vai trò mẫu" adds) hold a PIN-flagged permission with approval only in a permission group the role already works in (ADR-0268). Roles already written are not changed; to give an existing Bếp role the same reach, remove its with-approval grants outside Sales in People.
---
- **The Bếp preset is the kitchen and the pass.** A cook preset no longer holds the money and
  drawer acts with approval, so its bar shows Bếp and Khu ra món, not Hôm nay and Ca. A Phục vụ
  preset no longer reaches the drawer, and only the owner and manager presets may leave a kiosk.
  Roles already written keep what they hold (ADR-0268).
