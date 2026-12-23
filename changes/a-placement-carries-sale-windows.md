---
kind: added
upgrade_note: Migration 0119 adds `catalog_placements.availability` (jsonb, default `[]`); 0118 is reserved for the grants table. `MenuEntry` gains the additive `availability` field, left out while empty. A menu that carries a window is published only to a store on release 0.15.0 or later.
---
- **A menu item can be sold only at certain times (dayparts).** A placement takes `availability`,
  a list of weekly windows (weekdays plus a start and end minute in the store's local time, which
  may wrap past midnight). The compiler publishes them on the item's entry on every channel, and
  a store whose edge cannot read them keeps its last menu (ADR-0292 decision 3).
