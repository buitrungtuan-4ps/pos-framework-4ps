---
kind: added
---
- **Kitchen tickets follow the store's print bindings** (ADR-0297). A binding of
  `sales.order_line.fired` and a kitchen ticket prints its copies at each line's station, a named
  station or a named printer, for the channels it names, in place of the one ticket; with no
  binding a store prints exactly as before. Other documents follow in later releases.
