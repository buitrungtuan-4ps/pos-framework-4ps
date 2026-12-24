---
kind: added
upgrade_note: Additive event field: `sales.order_line.added` gains `price_list_code`, left off the wire while absent; its schema version and `PROTOCOL_VERSION` are unchanged, and a reader that does not know it ignores it.
---
- **A sale line records the price list that priced it (ADR-0302).** When a delivery app's order is
  priced from the app's own list, at intake or by a line the till adds to it, the line's
  `sales.order_line.added` names the list (say `APP_A`); a line priced at the channel's prices, or
  sold before this release, names none.
