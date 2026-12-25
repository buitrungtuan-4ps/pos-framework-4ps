---
kind: added
---
- **The console has a Settings area.** **Cài đặt** under Cửa hàng in the nav (`/settings`) lists
  every setting in the register in groups taken from the keys, with no list kept in the console.
  Each group says how many of its settings are not at their default and, for the store in
  context, how many are saved but not applied, from the preview of a settings publish
  (ADR-0323). A search finds a setting by its key or its name, with or without tone marks. On a
  wide screen the groups sit beside the open group; on a narrow screen or a touch screen a group
  opens as its own page. It is read-only for now: each setting links to **Shared settings**,
  which moved to `/shared-settings` and is opened from the area. A bookmark of the old address
  lands on the area.
