---
kind: added
upgrade_note: "A new setting, `receipt.print_bindings` (kind `SETTING_KIND_PRINT_BINDINGS`, default `[]`), and a new console permission, `console.print_bindings.manage` (Owner, Admin, Ops), which `PUT` and `DELETE /admin/settings` ask for beside `console.config.publish` when they write that setting; a `403` names it. The settings snapshot gains a `permission=` line. No store prints differently: the edge does not read the bindings yet."
---
- **HQ can write which act prints which document, where and how many times** (ADR-0297). The
  register takes `receipt.print_bindings`: a committed event, a document kind, the till's printer,
  each line's station, a named station or a named printer, and 0 to 5 copies, refusing guest paper
  at a station and a binding that would silence the receipt or the shift report. The console's
  editor and the edge's printing follow.
