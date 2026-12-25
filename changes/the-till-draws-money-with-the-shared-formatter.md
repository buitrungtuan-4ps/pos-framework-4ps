---
kind: changed
---
- **The till draws every amount with the one shared integer formatter.** `formatAmount` is now the
  formatter in `packages/shared/format/money.js`, fed by the store's published `number_format`
  with its symbol and position (ADR-0322). A store on the Vietnamese pack still reads `49.000₫`,
  and the Japanese and Indian packs still read `JPY 1,000` and `INR 261.45`. The till no longer
  guesses `₫` from the currency code: a store that has published no symbol yet, a till before its
  store's format has synced, or one under an older cloud or edge reads `VND 49,000` instead of
  `49,000₫`.
