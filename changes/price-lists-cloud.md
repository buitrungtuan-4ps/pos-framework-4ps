---
kind: added
upgrade_note: Migration 0121 adds `price_list_code` to `catalog_menu_price_rules` (default `''`, the channel's own rule) and widens its key to (menu, channel, price list); every stored rule keeps its meaning. A menu whose rules name a price list is published only to stores on release 0.15.0 or later.
---
- **A delivery app's price list can be authored and compiled (ADR-0300).** A channel price rule
  may name a price list (`price_list_code`), say "APP_A is dine-in plus 20 %", beside the
  delivery rule; the published menu carries the list's catalog, and an item without a typed base
  keeps its delivery price. A delivery connection names its list in the new `price_list`
  setting, and the quote and the drafts preview price on a list.
