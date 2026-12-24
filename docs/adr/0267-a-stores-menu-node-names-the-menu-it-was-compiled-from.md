# ADR-0267 — A store's menu node names the menu it was compiled from

**Status** Accepted 2026-12-08 under the owner's approval of UX Phase 3 · **Owner** @maintainers-architecture ·
**Date** 2026-12-08 · UX Phase 3 · Relates to [ADR-0033](0033-config-tree.md),
[ADR-0066](0066-cloud-catalog.md), [ADR-0122](0122-a-store-group-is-a-delivery-cohort.md),
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)

## Context

A tenant authors several menus, and `POST /admin/catalog/publish` compiles one of them, by
`menu_id`, into a store's `menu` and `layout` nodes. Nothing records which menu that was:

- **The node does not say.** The compiled `MenuBook` holds prices, not the menu it came from.
- **The bar cannot preview the menu.** ADR-0262's Áp dụng bar previews a node to find what is
  pending, and a menu preview needs a `menu_id`. So the bar says "Thực đơn: áp dụng ở màn Thực đơn".
- **Copy-from-store cannot carry the menu.** It has no menu id to copy.
- **The audit trail is not a source.** Phase 2 already rejected it as one: it is a compliance
  record, not state.

## Options considered

1. **A cloud table of each store's menu, written by every menu publish, with a read route.** This
   adds a migration and a store method. It also drifts from the node: a settings rollback, or a
   group batch or release that writes the node, would each need to update it too, or the table
   would name a menu the store no longer runs.
2. **An additive `menu_id` on the compiled `MenuBook`.** Chosen. The id rides inside the node it
   describes, so every write keeps the two together: a publish, a group batch, a release and a
   rollback alike.

## Decision

1. **`pos_proto::MenuBook` gains an optional `menu_id`.**
   - It is the menu the book was compiled from: a ULID string, and the head of its inheritance chain.
   - It is omitted when absent, and a book without it still loads.
   - The edge reads it and decides nothing with it. It names a menu and carries no prices.
   - The change is additive, so `PROTOCOL_VERSION` does not change.
2. **The one compile step sets it.** The cloud's menu compiler is the one step behind the menu
   publish, the preview, the group batch and the release. It writes `menu_id` into every book it
   compiles, so a preview of the same menu matches the node a store holds.
3. **The console reads it from the node list.**
   - `GET /admin/stores/{store_id}/config/nodes` adds `menu_id` to the `menu` row when the
     effective node carries one. The field is additive.
   - The route still returns no configuration values: a menu's id is not one of them, and the route
     needs `console.data.read` as before.
4. **The Áp dụng bar carries the menu.**
   - For a store whose node names a menu, the bar previews and applies `menu` with that id, after
     `tax` (ADR-0122 §7, ADR-0262 decision 2).
   - The line "Thực đơn: áp dụng ở màn Thực đơn" goes.
   - A store whose node names no menu still has to be published from the Menu screen once: its
     menu was published before this, or never. Until then the bar says so for that store only.
   - Copy-from-store stages the source store's menu id for the new store (ADR-0262 decision 6).

## Consequences accepted

- **`pos-proto` changes**, so the owner reviews it (AGENTS.md §6). The change is one optional field,
  with a round-trip test and the old shape still loading.
- **A store published before this shows its menu as changed** on its next menu publish, because the
  id is added. That is the field arriving, not a price change, and the preview diff shows only
  `menu_id`.
- **The id shows which menu a store runs, not whether its prices are current.** The preview answers
  that, as it does for every other node.
