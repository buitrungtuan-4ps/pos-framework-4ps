---
kind: added
upgrade_note: "`GET /v1/qr/menu` gains `limits`, `number_format` and `currency_exponent`, and the guest reads `GET /v1/qr/menu` and `GET /v1/qr/order_status` take the table token in the `pos-table-token` request header and answer with `Vary: pos-table-token`; the `table_token` query parameter is still read after the header and is deprecated (the status stream keeps it). `POST /v1/qr/orders` now refuses a line of more than 20 of an item (`400`), the bound the guest page already applied, so no order the page sends is refused. Additive; no protocol version change (ADR-0324)."
---
- **The guest menu says the order's bounds and how the store writes money.** `GET /v1/qr/menu`
  answers `limits` (30 lines, 20 of an item on a line, which the intake now enforces), and the
  store's published `number_format` and `currency_exponent`. The table token travels in the
  `pos-table-token` header, so it stays out of proxy logs and browser history.
