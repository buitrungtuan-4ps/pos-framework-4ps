---
kind: removed
upgrade_note: "Channels & payments no longer edits a store's sales channels, payment methods, QR ordering limits or delivery app policies: they are saved as drafts and applied in Settings (ADR-0331). Its address, its QR switch and its allowed-origins card stay; no API, event or permission changes."
---
- **Channels & payments keeps only the QR switch and the allowed origins.** Its sales channel,
  payment method, QR guardrail and delivery app policy cards, which publish straight to the store,
  are gone; the screen links to the Settings group where each is edited, saved as a draft and
  applied (UI standard v2 step 4.9).
