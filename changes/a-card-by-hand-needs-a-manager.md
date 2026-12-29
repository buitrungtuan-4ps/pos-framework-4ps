---
kind: added
---
- **A card recorded by hand at a store with a card terminal needs a manager** (ADR-0353). The setting
  `billing.card_by_hand` says who may: with a manager (the default), the cashier alone, or nobody. The manager is
  recorded with the payment. A store with no card terminal records cards by hand as before.
