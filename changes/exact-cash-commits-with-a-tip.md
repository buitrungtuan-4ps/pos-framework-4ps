---
kind: changed
upgrade_note: "On the table pay screen, Exact (Vừa đủ) now takes the cash in one tap with a tip added too, for the sale plus the tip, instead of choosing that amount for Take cash; tell cashiers before the release. No setting, protocol or permission changes (ADR-0336)."
---
- **A tipped cash settle is one tap shorter.** On the table pay screen, **Exact** shows the sale
  plus the tip chosen and takes the cash for that amount in one tap, as it already did with no tip,
  so a tipped dine-in cash settle is three taps (pay, tip, Exact), down from four. The tip stays its
  own tap before Exact, a note key still chooses the amount for **Take cash**, and Exact waits, like
  every cash key, until the bill's figure is in (ADR-0336).
