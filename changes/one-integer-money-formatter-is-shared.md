---
kind: added
---
- **One money formatter, integer only, for every front end** (ADR-0322). `packages/shared/format/money.js`
  draws an integer `amount_minor` from its digits in the store's published marks, with the currency
  symbol where the store's `number_format` puts it (`49.000₫`) and the ISO code where it names none
  (`JPY 1,000`). Shared test vectors hold it and the receipt's figures to the same digits, marks and
  groups. No screen uses it yet and no receipt changes; the till, the console and the guest page
  adopt it in their own changes.
