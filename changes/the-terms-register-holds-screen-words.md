---
kind: added
---
- **The chosen words cannot drift back.** `packages/shared/i18n/terms.json` registers one word per
  concept (sold out, sent to kitchen, the dish list, the till's nav overflow) and the Vietnamese
  tone-mark style, and `cargo xtask i18n` fails a till, console or guest catalogue that uses a word
  the register forbids, a named key that does not read the chosen word, or «hoá»-style spelling.
