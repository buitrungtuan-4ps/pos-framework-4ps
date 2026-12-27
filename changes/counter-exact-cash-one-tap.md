---
kind: changed
upgrade_note: "At the counter, Exact (Vừa đủ) now takes the cash in one tap, for the sale plus any tip chosen, instead of choosing that amount for Take cash, as on the table pay screen; tell cashiers before the release. No setting, protocol or permission changes (ADR-0336)."
---
- **The counter's Exact takes the cash in one tap.** At the counter, **Exact** shows the sale plus
  any tip chosen and takes the cash for that amount in one tap, as the table pay screen's does, so a
  counter cash charge is two taps (charge, Exact), down from three, and three with a tip, down from
  four. A note key still chooses the amount for **Take cash**. Exact waits until the order's bill is
  open and while a settle is out, so a second tap sends nothing (ADR-0336).
