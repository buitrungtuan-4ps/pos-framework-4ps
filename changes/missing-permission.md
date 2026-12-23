---
kind: added
upgrade_note: Additive. A console `403 PERMISSION_DENIED` for a missing permission gains `missing_permission` and `missing_permission_label_key` in its error body, and an edge `PERMISSION_DENIED` refusal gains the `pos-missing-permission` and `pos-missing-permission-label-key` headers; every other error keeps its exact bytes, and a client that ignores the new fields sees no change.
---
- **A refusal names the permission that is missing.** The console's `403` and the till's refusals now
  say which permission the person lacks, as its id and as the translation key of its label
  (`permission.<id>`), so a screen can say "You need: <label>. Ask someone who holds it." instead of
  "insufficient permissions" (ADR-0294 decision 4).
