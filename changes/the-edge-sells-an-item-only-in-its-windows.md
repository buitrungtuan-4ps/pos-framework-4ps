---
kind: added
---
- **The store sells a windowed item only in its windows.** The edge reads the time in the store's
  timezone and refuses a line for an item, or a modifier, outside every window its menu sells it
  in, as it refuses a sold-out item (`ITEM_NOT_SELLABLE`). `GET /api/menu` carries each item's
  `availability` and shows it unavailable outside its windows (ADR-0292 decision 3).
