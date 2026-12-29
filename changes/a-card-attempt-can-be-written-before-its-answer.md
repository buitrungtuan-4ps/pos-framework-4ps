---
kind: added
---
- **A card payment has an outcome for "asked, not answered yet"** (`PAYMENT_OUTCOME_REQUESTED`), and a card
  terminal is asked about an attempt by the store's own id. Nothing writes the outcome yet; reports count
  only captured payments, as before.
