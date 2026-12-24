---
kind: changed
---
- **The console and the till carry no brand** (ADR-0274). The console's title reads "POS Console"
  in every language and the till's status bar reads "POS"; the new-store wizard's Vietnamese preset
  is "Khởi đầu Việt Nam" / "Vietnam starter" / "ベトナム標準"; placeholders and test data use
  neutral names ("Demo Pizza", `example.com`). A tenant that wants its own name on the till can
  set `app.brand` with a wording override (ADR-0273).
