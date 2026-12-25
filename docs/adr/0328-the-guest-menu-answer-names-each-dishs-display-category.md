# ADR-0328 — The guest menu answer names each dish's display category, and the categories in order

**Status** Accepted 2026-12-25 under the owner's decision of 2026-12-25 (write the record, then add
the categories the guest page's sticky chips need) · **Owner** @maintainers-architecture · **Date**
2026-12-25 · Extends [ADR-0324](0324-the-guest-page-is-independent-regions-on-a-static-shell.md)
decision 3 · Relates to [ADR-0066](0066-cloud-catalog.md),
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md),
[ADR-0288](0288-a-display-category-may-have-a-parent.md),
[ADR-0312](0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)

## Context

- Step 5.3 of the UI standard gives the guest page sticky category chips above the menu, so a guest
  can jump to "Pizza" or "Drinks" in a 96-dish list. `GET /v1/qr/menu` answers items, groups,
  limits and the number format (ADR-0324 decision 3), and no category. The page cannot draw a chip.
- The catalogue already has the fact. Display categories are the presentation taxonomy a screen
  groups by (ADR-0066 entity 11, ADR-0288), distinct from the operational item category. The
  catalogue publish compiles them per sales channel into the `layout` node (`pos_proto::LayoutBook`),
  in display order, each with its buttons naming `menu_item_id`s. The QR channel has its own plan,
  or the book's fallback. The menu answer reads the `menu` node of the same effective document and
  never the `layout` node.
- A display category carries one `name` today. Unlike items and groups
  (`display_name_translations`), it has no per-language names in the catalogue or on the wire.
- The menu answer is described by `GuestMenu` in `crates/pos-cloud/src/qr_http/menu.rs` and its
  tests. No OpenAPI document lists `/v1/qr/*`; the route snapshot (`docs/snapshots/routes.txt`)
  holds edge routes only.

## Options considered

| | Option | Against it |
|---|---|---|
| A | The page groups by nothing; a search only | The chips the owner approved are not built |
| B | **Two additive fields from the published `layout` node's QR plan** | A second node read per built menu |
| C | Categories nested in the answer, items inside them | Renames the shape: `items` would move, which is forbidden for a published answer |
| D | Group by the operational item category | Not what the store lays out for the channel; tax and report groups leak to the guest |

**B.**

## Decision

1. **`categories`**: a new array on the menu answer, the QR channel's top-level display categories
   in display order (`LayoutBook::plan_for(SalesChannel::Qr)`, which falls back to the book's
   fallback plan). Each entry is `{ "display_category_id", "name" }`. A category with no dish the
   answer lists is left out, so no chip leads nowhere. Always present; empty where the store
   publishes no layout or the plan holds none of the dishes.
2. **`display_category_id`** on each item: the first top-level category in that order that holds a
   button for the item, in its own buttons, its sub-categories or its children at any depth
   (ADR-0288). Left off the item where no category holds it; the page lists such dishes after the
   categorised ones, under no chip. A dish laid out in two categories is listed once, under the
   first. `items` keeps the menu's order; the page orders by category.
3. **The name in the asked language**, by the rule items follow: the translation for the answer's
   `language` where the catalogue carries one, else the category's own `name`. The catalogue carries
   no translation for a display category today, so every language reads the one name until it does.
   Adding translations to display categories is a catalogue and `pos-proto` change with its own
   record; this answer then follows it with no change of shape.
4. **Names follow `docs/naming-and-api.md`**: an array is plural (`categories`), a reference keeps
   the referenced key's name (`display_category_id`, as `pos_proto::DisplayCategory` names it).
5. **Additive only.** Nothing in the answer is removed, renamed or moved. An older page ignores both
   fields. The built-menu cache key (ADR-0316 decision 3) already carries the store's published
   configuration version, which covers the `layout` node, so a re-laid-out menu answers a new
   `ETag`.

## Consequences accepted

- The menu answer grows by one short entry per category and one id per item: about 30 B per dish
  before compression. The menu answer's budget (ADR-0324 decision 2) is measured with them.
- Building a menu deserialises the `layout` node as well as the `menu` node, once per cache miss.
- **OpenAPI**: none of the generated documents (`docs/openapi*.json`) lists `/v1/qr/*`, so this
  changes no snapshot. The implementing pull request runs the generators and shows they produce no
  difference, and the answer's shape stays pinned by the `qr_http::menu` tests and an integration
  test. Describing the guest routes in an OpenAPI document is a separate change.
- No event, permission, setting, `pos-proto` type or protocol version changes. The page's chips are
  step 5.3's, in their own pull request.
