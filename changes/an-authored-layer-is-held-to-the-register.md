---
kind: fixed
---
- **A store's authored layer is checked like a setting.** `PUT /admin/stores/{store_id}/config/{level}`
  now refuses, with the reason `PUT /admin/settings` gives, a layer that adds or changes a register
  setting to a value it does not take (for example a named template on a kind this release does
  not print, or a print binding of no known shape), instead of publishing a `receipt` node the edge
  would refuse to read. Settings a layer carries unchanged are not checked again.
