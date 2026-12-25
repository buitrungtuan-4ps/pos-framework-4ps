---
kind: changed
---
- **The guest page writes prices as the store does.** Prices and the estimated total are written
  from the integer amount's digits with the store's published number format, so a Vietnamese menu
  reads `49.000₫` like the till, instead of the browser's own currency style; a store that publishes
  no symbol shows the currency code before the amount. The page takes its order bounds from the
  menu answer and sends the table token in a request header rather than in the address (ADR-0324).
