---
kind: added
upgrade_note: "Migration `0123` adds `role_templates.discount_ceilings`, a `jsonb` list that defaults to `[]` and refuses anything that is not a list. It copies and converts nothing, so every role keeps the ceiling it had. `GET /admin/roles` and `GET /admin/roles/{role_id}` return `discount_ceilings` on every role. Every existing write keeps the stored list."
---
- **A role can hold a discount ceiling per currency** (ADR-0303). Each role now stores a list of
  ceilings, one per currency (`{currency_code, amount_minor}`), and the role reads return it. It is
  empty for every role. Later changes let the console fill it, and give each store the figure in its
  own currency.
