---
kind: added
---
- **A country pack names its tax caption and civil time.** `GET /admin/countries` answers
  `tax_registration_label` ("MST", "登録番号", "GSTIN") and `timezone` where the pack names them,
  and `einvoice_symbols`, whether the pack allocates e-invoice symbols. A country module states
  them with `tax_registration_label()` and `civil_timezone()`, which default to none (ADR-0269).
