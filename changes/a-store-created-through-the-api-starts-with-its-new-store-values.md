---
kind: security
upgrade_note: "`POST /admin/stores` now gives the store it creates the new-store values (the New store column of configuration.md), including `permissions.enforced = true`, and answers them as `new_store_values`. A script that created stores and expected them to run unenforced must pause the new store with `POST /admin/stores/{store_id}/permissions/pause`. Existing stores are not touched."
---
- **A store created through the API checks each person's permissions from its first day.** Before,
  only the console's wizard gave a new store its new-store values, with a second call; a store a
  script or a partner created ran with `permissions.enforced` off.
