---
kind: added
---
- **A Vietnamese e-invoice has a rule for a combo's goods rows.** `pos-country-vn` gains
  `einvoice::combo_goods_rows`: one row per combo at its price while every part it was taxed in
  shares a rate, which is always so under today's VN rates, and one row per rate otherwise, the
  rows summing to the combo's price (ADR-0295 decision 8). It is the safe default until legal
  answers `CONFORMANCE.md` R25. No invoice changes.
