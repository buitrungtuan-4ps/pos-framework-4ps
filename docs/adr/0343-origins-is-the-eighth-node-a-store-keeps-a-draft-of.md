# ADR-0343 — `origins` is the eighth node a store keeps a draft of

**Status** Accepted 2026-12-28 (the owner delegated step 4.9 decisions to the reviewer) · **Owner**
@maintainers-architecture · **Date** 2026-12-28 · Amends
[ADR-0331](0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)
decisions 1 and 2 (the seven nodes) · Relates to
[ADR-0111](0111-a-second-origin-may-address-the-edge.md),
[ADR-0323](0323-settings-are-authored-then-published.md) decision 8

## Context

- ADR-0331 gives seven form-driven Store-layer nodes a saved draft: `PUT` with `publish: false`, one
  row per store and node, the draft routes, a derived preview, staleness and audit.
- `origins` (ADR-0111, `PUT /admin/config/origins`) is the same shape, a store-scoped list a form
  authors, but it still publishes on every write. It is the last card on the console's Channels &
  payments screen, which step 4.9 removes once the Settings area can edit what it holds.
- Moving the card into the Settings area as it is would put the area's only publish-on-save form
  beside drafts that wait for Apply, two behaviours on one page.

## Options considered

| | Option | Against it |
|---|---|---|
| A | **`origins` becomes ADR-0331's eighth draft node** | One more row per store at most |
| B | Move the publish-on-save card into the Settings area | Two behaviours in one area; nothing for a second admin to see before it goes live |
| C | Keep the Channels screen for one card | A screen and a nav place for one list; settings stay in two places |

**A.**

## Decision

1. **`origins` joins ADR-0331's draft nodes**, the eighth, with every rule of that record unchanged:
   one draft per `(tenant, store, node)`, saving again replaces it, `base_version_id`, `saved_by`,
   `save_time`, RLS by tenant, deleted on publish, discard or store archive.
2. **`PUT /admin/config/origins` takes an optional `publish`** (default `true`; older clients behave
   as before). With `false` it runs every check its publish runs, including ADR-0111's
   `validate_origins`, saves the draft and answers `202` with it. The permission stays
   `console.config.publish`.
3. **The draft routes, the preview with `draft: true`, staleness (`CONFIG_DRAFT_STALE`,
   `accept_stale`) and audit** (`config.origins.save`, `config.origins.discard`, the publish's
   `after` naming its version and, from a draft, who saved it and when) apply as for the other
   seven. The draft publishes through the node's own batch compile.
4. **The console edits `origins` in the Settings area** as a draft, then the Channels screen goes,
   its address redirecting to the area (a console route, not a published one).

## Consequences accepted

- An additive admin API change: one optional field and one `202` answer on one route. The OpenAPI
  document and the console's types are regenerated. No migration: the table has no node constraint.
- No `pos-proto`, event, port, permission or edge change; the edge never sees a draft.
- At most eight rows per store instead of seven, still bounded by the fleet.
- **Multi-country:** nothing depends on a country. **Performance:** one row and one preview more
  per store, read only when the area opens.
- **UX:** one behaviour in the area; a second origin is reviewed before it reaches the store.
