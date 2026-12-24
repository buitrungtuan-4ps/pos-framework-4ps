---
kind: added
---
- **A published menu carries each option's price for its channel, and each item's own rules for a
  shared group (ADR-0291).** The compiled `menu` node gains, additively, a group's `options` (price,
  preselected, maximum quantity), `pricing_mode`, `split` and `kitchen_only`; an entry's
  `modifier_assignments` and `standalone`. A menu whose groups have no options compiles exactly as
  before. The store starts using them in a later change.
