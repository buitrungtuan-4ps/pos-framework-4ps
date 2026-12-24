---
kind: added
upgrade_note: Migration 0122 adds `list_prices` (`jsonb`, default `[]`) to `catalog_placements`; every stored placement reads as having none, and nothing compiles them yet, so every published menu is unchanged.
---
- **A placement can hold an item's price on a price list (ADR-0302).** `POST` and `PUT` on a
  placement take `list_prices`, say "Cola on APP_A: 33,000 ₫", one per channel and list, and refuse
  a malformed code, a negative price or a repeat; a console that does not send them leaves them as
  they are. They are stored apart from the channel prices; the published menu does not use them
  yet.
