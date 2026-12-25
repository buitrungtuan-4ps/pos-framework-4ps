---
kind: added
upgrade_note: "Migration 0131 adds `catalog_display_categories.sort` (integer, default 0). The admin display-category create and update take an optional `sort` and every read answers it; an update that leaves it out keeps the stored value. Siblings compile by `sort` first, so nothing moves until somebody orders the tabs."
---
- **The till's screen tabs are in the order the console sets** (ADR-0312). On the menu's sales-screen
  tab, *Order of the screen tabs* reorders the till's tabs, or a tab's children, by dragging or with
  the arrows. The order reaches the stores with the menu.
