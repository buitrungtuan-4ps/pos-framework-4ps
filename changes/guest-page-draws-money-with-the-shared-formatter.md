---
kind: changed
---
- **The guest page draws money with the till's own formatter.** Prices and the estimated total
  come from the same integer formatter and test vectors as the till and the console
  (`packages/shared/format/money.js`), which the cloud now also serves at `/qr/money.js`, so the
  three can no longer disagree. What a guest reads is unchanged: `49.000₫` for a Vietnamese store
  (ADR-0322, ADR-0324).
