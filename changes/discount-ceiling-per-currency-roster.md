---
kind: changed
upgrade_note: "When the cloud compiles a store's `permissions` node, each role's ceiling is now the `discount_ceilings` entry for the currency the store's published `locale` names. Without such an entry, or with no known currency, it is the role's `discount_ceiling_minor` as before. The node's shape, the protocol and the edge do not change, and a role with an empty list publishes exactly what it did. A store whose currency changes needs its people published again."
---
- **Each store reads a role's discount ceiling in its own currency** (ADR-0303). A store's roster
  gives each person the ceiling their roles set for the store's currency, the highest across their
  roles. A store in India gets the rupee figure and a store in Vietnam the đồng figure. A currency the
  role names no figure for falls back to the role's single ceiling, and with neither every discount
  still needs a manager.
