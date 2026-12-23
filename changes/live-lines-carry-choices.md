---
kind: added
---
- **A live order's lines carry their options as a tree.** `GET /api/orders/live` adds
  `modifier_choices` to a line that has them (each option's parent, group, quantity, price and
  name), so a kitchen board that rebuilds can indent "no ice" under the cola and print a half as
  "½"; a receipt's lines keep the tree too, translated like the flat names (ADR-0291 decision 10).
