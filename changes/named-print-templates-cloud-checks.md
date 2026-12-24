---
kind: added
---
- **A named print template's lines must be in the translation grid, and a binding must name a
  template that exists** (ADR-0297 decision 2). A `receipt.document_templates` key the tenant's
  grid has no English value for is refused with `UNKNOWN_TRANSLATION_KEY`, as for a receipt
  template. A `receipt.print_bindings` binding whose `template_id` is not held for its document at
  every store the write reaches is refused with `PRINT_TEMPLATE_UNKNOWN`.
