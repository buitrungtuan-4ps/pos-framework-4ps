---
kind: added
upgrade_note: New settings `receipt.modifier_rows` (default `RECEIPT_MODIFIER_ROWS_REQUIRED`) and `einvoice.combo_rows` (default `EINVOICE_COMBO_ROWS_ONE_ROW_WHEN_RATES_MATCH`), at tenant, brand, store-group and store scope, with no country preset, so no store changes until a value is set. The `receipt` and `einvoice` nodes gain the two fields additively, left out at their defaults. `pos_country_vn::einvoice::combo_goods_rows` takes the store's `EInvoiceComboRows` as a third argument.
---
- **Two readings that wait on legal are settings (ADR-0298).** `receipt.modifier_rows` set to
  `RECEIPT_MODIFIER_ROWS_OPTIONAL` lets a receipt template leave out the modifier rows even where
  the store's country requires them (VN R14). The cloud takes such a template only where every
  store it reaches, and its own scope, resolve to `OPTIONAL`, and the edge prints the rows
  whatever the template says while the value is `REQUIRED`. `einvoice.combo_rows` set to
  `EINVOICE_COMBO_ROWS_ROW_PER_COMPONENT` lists a combo on the Vietnamese e-invoice one row per
  component (VN R25). A value the country pack forbids is refused and never applies, so the legal
  answer becomes one `forbidden_settings` entry.
