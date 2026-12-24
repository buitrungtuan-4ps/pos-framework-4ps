---
kind: added
upgrade_note: Migration 0117 adds `catalog_menu_price_rules`. Additive; a menu with no rule compiles exactly as before.
---
- **A channel's prices can follow one base (ADR-0292).** A menu can say "delivery is dine-in plus
  18 %, rounded to 1,000" or "take-away is dine-in" once, instead of a price typed for every item;
  a price typed for one item still wins, and a store menu's rule wins over its brand menu's.
  Chained or ill-formed rules are refused naming the field.
