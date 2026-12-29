---
kind: added
---
- **A store says what became of an erasure** (ADR-0359): it masked a record, it held none, or it refused.
  An issued invoice's buyer is refused by default; `einvoice.buyer_erasure` allows it, with a recorded
  confirmation that legal does. The store still masks a buyer at its own retention period.
