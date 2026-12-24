---
kind: added
---
- **A delivery app's order is priced from its own price list (ADR-0300).** Where the store's
  vendors node names a price list for the app and the published menu carries it, the store prices
  every line of that app's order, and any line the till adds to it, from the list; otherwise from
  the delivery prices, as before. The app's price source and tolerance apply on top.
