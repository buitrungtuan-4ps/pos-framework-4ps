---
kind: added
upgrade_note: Additive. `sales.order_line.added` gains `modifier_choices`, left off the wire while empty, so every line written before it, and every line a till sends without choices, keeps its bytes; the till routes `POST /api/tables/{id}/lines` and `POST /api/orders/{id}/lines` accept an optional `modifier_choices`, and an older till that never sends it is served as before.
---
- **A line carries its options as a tree.** A till may send `modifier_choices` — each option with
  its quantity and the earlier choice it is chosen for, such as the cola of a set lunch and "no
  ice" under it. The edge holds the item and every chosen option to its own groups, adds a nested
  option once per unit of its parent, and records the tree on the line with each option's group,
  published price and name, beside the flat list of modifiers older readers use (ADR-0291
  decision 10).
