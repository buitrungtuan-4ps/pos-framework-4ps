---
kind: changed
upgrade_note: "On the pay screen, Exact (Vừa đủ) now takes the cash in that one tap instead of choosing the amount for Take cash; tell cashiers before the release. No setting, protocol or permission changes (ADR-0321 decision 8)."
---
- **Exact cash settles a table in one tap.** On the pay screen, **Exact** is now the cash tender
  itself, so a dine-in cash settle is two taps from the order screen, down from three. A note key
  still chooses the amount and **Take cash** takes it, and so does the first key when a tip is
  added. A mis-tap is bounded as every settle is: the keys give way to the pending screen at once,
  so a second tap sends nothing, and a settled bill is voided with approval (ADR-0321).
