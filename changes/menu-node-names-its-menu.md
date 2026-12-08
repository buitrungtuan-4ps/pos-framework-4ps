---
kind: added
upgrade_note: The published `menu` node (pos_proto::MenuBook) gains an optional `menu_id`, and `GET /admin/stores/{store_id}/config/nodes` answers it on the `menu` row. Both are additive; an edge ignores the field and PROTOCOL_VERSION does not change. A store's next menu publish shows `menu_id` as the one change when its prices did not move.
---
- **A store's menu node names the menu it was compiled from**, and the configuration node list says
  which menu each store runs (ADR-0267).
