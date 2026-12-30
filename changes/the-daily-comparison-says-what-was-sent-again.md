---
kind: added
---
- **HQ is told when a store sent events again.** The Reconciliation screen says how many, and the Warning
  **Events sent again: check the reports** names the store: its reports may count them twice until they are
  rebuilt from the log. It stays until somebody acknowledges it (ADR-0381).
- **Events that cannot be recovered are acknowledged with a reason.** **Events missing from POS Cloud** then
  closes and is not raised again for those days. The reason is kept and audited.
- A day in a month being archived no longer counts as missing events.
