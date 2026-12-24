---
kind: added
upgrade_note: Additive wire fields: the `menu` node's book gains `price_lists` and a `vendors` node entry gains `price_list_code`, each left out while empty, so every published node is byte-identical until a list is authored; nothing compiles one yet.
---
- **A delivery app's own price list has a wire shape (ADR-0300).** The menu book can carry a
  catalog per price list under a channel, a vendor can name the list its orders are priced from,
  and `pos-core` holds the order a list price is found in: the price typed for the list, else the
  list's rule on the typed base, else the channel's price.
