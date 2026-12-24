---
kind: changed
---
- **Đợt phát hành is the one way to push configuration to many stores** (UX Phase 5, ux-hq #9).
  A new release is one panel: a store group or a picked list of stores, any of the thirteen nodes
  (the six per-store settings copied from a chosen store), and now, each store's own clock or one
  moment; **Hẹn giờ** writes and schedules it at once. Store groups only manage their members and
  link to a release for the group; the "Thêm vào đợt phát hành" buttons on the publish bars are
  gone. `POST /admin/store-groups/{group_id}/publish` is deprecated: it stays, and the console no
  longer calls it.
