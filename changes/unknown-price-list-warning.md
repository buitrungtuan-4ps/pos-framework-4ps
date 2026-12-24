---
kind: added
---
- **Publishing integrations warns of a price list the store's menu does not have (ADR-0302).** When
  a delivery connection names a list, say APP_Z, that no rule or list price on the store's
  published menu names, the publish still goes ahead, answers `unknown_price_lists`, and the
  console says those apps' orders are priced at the delivery prices.
