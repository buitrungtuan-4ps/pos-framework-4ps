---
kind: added
upgrade_note: "A new setting, `receipt.document_templates` (kind `SETTING_KIND_DOCUMENT_TEMPLATES`, default `[]`), and a new console permission, `console.print_templates.manage` (Owner and Admin by default, not Ops), which `PUT` and `DELETE /admin/settings` ask for beside `console.config.publish` when they write that setting; a `403` names it. `PUT /admin/stores/{store_id}/config/{level}` now refuses, with the same `403`, a layer that adds, changes or removes `receipt.print_bindings` or `receipt.document_templates` for a role without that setting's own permission, and `POST /admin/stores/{store_id}/config/rollback` by such a role no longer holds those settings at the store (the audit lists them under `settings_not_held`). A `receipt.print_bindings` binding of a kitchen ticket may now carry a `template_id`; on any other kind it is still refused with `PRINT_TEMPLATE_NOT_AVAILABLE`. The settings snapshot gains the setting and its `permission=` line. No store prints differently yet."
---
- **HQ can name templates that a print binding prints with** (ADR-0297 decision 2). The register
  takes `receipt.document_templates`: up to 64 templates, each with a `template_id`, the document
  it is for, and header and footer lines from the translation grid. In this release they are for
  kitchen tickets only. A kitchen ticket's binding may name one by `template_id`. The edge's
  printing and the console's editor follow.
