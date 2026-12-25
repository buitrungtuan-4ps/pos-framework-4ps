---
kind: added
upgrade_note: "New settings `menu_screen.default_category_id` and `menu_screen.favourites_category_id` (a new setting kind, `SETTING_KIND_DISPLAY_CATEGORY`), at tenant, brand, store-group or store scope, both none by default, so no store changes until one is set. `GET /api/layout` gains the optional `default_category_id` and `favourites_category_id`. The catalogue's `menu_buttons` gains the optional `favourites` property. The demo store gains `POS_DEMO_PROFILE=large-menu-favourites`."
---
- **A store chooses the tab its order screen opens on, and a row of favourites** (ADR-0312). On the
  Settings screen, pick a screen tab for *Tab the order screen opens on*, and one for *Favourites
  row*: its dishes sit above the tabs on every tab, one tap each. Set for every store, a brand, a
  store group or one store.
