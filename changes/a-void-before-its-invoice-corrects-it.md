---
kind: fixed
---
- **An invoice that reaches the cloud late is submitted, and one whose bill was voided is still corrected.** The
  e-invoice feed passed over an invoice whose event arrived behind the last one it had read, and forgot a
  void that arrived before its bill's invoice. It now reads events in the order they arrive and keeps such
  a void until the invoice comes.
