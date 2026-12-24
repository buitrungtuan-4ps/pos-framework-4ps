---
kind: added
upgrade_note: Paper changes for existing Japanese stores. A store whose display language is `ja` printed English labels on its receipts, pre-bills, copies, shift reports, X reads, void and handover slips, delivery slips, kitchen tickets and order checks; after this release it prints them in Japanese (小計, 消費税, 控え, 仮伝票, 注文確認, 精算レポート…). A store whose `printing.receipt_language` or a station's `ticket_language` is `RECEIPT_LANGUAGE_COUNTRY` and whose `locale.country_language` is `ja` printed in its display language; it now prints in Japanese, labels and the menu's Japanese item names alike. Japanese prints only on a store PC that holds a Japanese font (the start-up font coverage line says whether it does); install one before upgrading such a store, or a Japanese label is a line the printer cannot draw. A PC with no fonts at all still prints English labels. No configuration, protocol or permission change.
---
- **Japanese stores print their receipts and slips in Japanese.** The edge had paper labels in
  English and Vietnamese only, so a store printing in Japanese got English. Every label now has a
  Japanese form, in the words a Japanese register uses: 小計, 消費税, 控え for a copy, 仮伝票 for a
  pre-bill, 点検 and 精算 for an X and a close, 中間回収 for a drop to the safe, and 注文確認 for
  an order check.
