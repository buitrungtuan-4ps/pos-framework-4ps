---
kind: fixed
---
- **A placement saved over a newer copy reloads the menu.** When someone else changed an item's
  placement after the editor opened, the save is still refused, and the editor now closes and
  reloads the menu's items so the operator reopens what actually changed. Before, it stayed open on
  the stale copy.
