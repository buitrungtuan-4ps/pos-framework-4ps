---
kind: added
upgrade_note: "The settle, card and payment answers gain an optional `receipt_prints` (each paper's `binding_id`, `copy` and `print`), present only when the store's print bindings print more than the one receipt; `receipt_print` still reports the original."
---
- **A receipt prints as many copies, and where, the store binds** (ADR-0297). A binding of
  `billing.bill.settled` and the receipt prints at the till's printer or a named counter printer;
  the first paper is the original and every other is marked COPY with no personal value. With no
  binding the store prints the one receipt as before.
