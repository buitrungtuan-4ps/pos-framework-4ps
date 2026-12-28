# ADR-0331 — A store's form-driven config nodes keep a saved draft until it is published

**Status** Accepted 2026-12-26 under the owner's decision of 2026-12-26 (write a record and change
the server, so the remaining node editors save as authored before they move into the Settings
area); amended in part by [ADR-0343](0343-origins-is-the-eighth-node-a-store-keeps-a-draft-of.md)
(`origins` is the eighth node) · **Owner** @maintainers-architecture · **Date** 2026-12-26 · Implements
[ADR-0323](0323-settings-are-authored-then-published.md) decision 7 · Amends
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)
decision 1 (the memory-held class) · Relates to [ADR-0125](0125-a-release-is-one-decision-many-writes.md),
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md),
[ADR-0306](0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md),
[ADR-0326](0326-the-settings-node-is-previewed-not-batch-published.md)

## Context

Seven Store-layer nodes are written only by a route that publishes in the same request:
`locale`, `store_profile`, `channels`, `tender`, `qr`, `vendors` (each `PUT /admin/config/…`) and
`capabilities` (`PUT /admin/config/capabilities`). None of their fields is a register setting, and
nothing on the server keeps a value that is saved but not live. The console holds `locale`,
`store_profile`, `capabilities`, `channels` and `tender` edits in memory (ADR-0262 decision 1),
which a reload loses and a second admin cannot see; `qr` and `vendors` are never pending at all.
ADR-0323 decision 7 keeps them out of the Settings area until each node "gains an authored store
of its own", by its own record. This is that record, one mechanism for all seven.

## Options considered

| | Option | For | Against |
|---|---|---|---|
| A | **A draft table, one row per store and node; `publish: false` on each route** | Survives a reload, seen by every admin, one shape for seven nodes; the publish path stays the only way a version is born | A new table, three new routes, a staleness rule |
| B | A fifth, unpublished layer inside the store's config tree | No new table; reuses the tree's write check | Unpublished data in the row every store syncs from; every compose and diff must skip it |
| C | Make the nodes register settings and save them through `/admin/settings` | One mechanism with register settings | Changes `pos-proto`'s register and the edge's node shapes; lists (tender order, address lines) do not fit one key per field |
| D | Keep console memory (ADR-0323 decision 7 as it is) | Nothing to build | Lost on reload, invisible to a second admin, no conflict check |
| E | A changeset resource across nodes (ADR-0262 option 1) | One audit row per batch | A second way for a config version to be born, which ADR-0125 and ADR-0262 rejected |

**A.**

## Decision

1. **One draft per store and node.** A new table `config_node_drafts` keeps, per
   `(tenant_id, store_id, node)`: the route's request body without the tenant and store, the
   `base_version_id` (the newest version that wrote the node when the draft was saved, or null),
   `saved_by` (the admin id) and `save_time`. Saving again replaces the row. RLS by tenant as
   every config table. At most seven rows per store, so the table is bounded by the fleet.
2. **`publish: false`.** Each of the seven `PUT` routes takes an optional `publish` (default
   `true`; older clients behave as before). With `false` it runs every check its publish runs
   today, including the candidate's validation against the store's current tree and ADR-0169's
   confirmation, then stores the draft and answers `202` with it. Nothing is published. The
   permission is the route's own (`console.config.publish`).
3. **Read, discard, publish.** Three additive routes, behind the same permission:
   `GET /admin/config/drafts?tenant_id&store_id` lists a store's drafts, each with `stale`
   (decision 5); `DELETE /admin/config/drafts?tenant_id&store_id&node` discards one;
   `POST /admin/config/drafts/publish` with `tenant_id`, `store_id`, `node` publishes one. The
   publish runs the node's own publish function on the stored body, so every check runs again and
   side effects are the route's own (a `locale` that changes the country republishes settings,
   ADR-0318 decision 4; `qr` aligns `channels`). The draft is deleted once the version is saved. A
   draft left behind by a failure after that point equals what the store runs, so it is not pending.
4. **Pending is derived.** `POST /admin/config/preview` takes an optional `draft: true`. With it the
   stored draft is compiled by the node's own function and diffed against what the store runs, as
   today. `locale` and `store_profile` gain a preview this way only. No draft answers
   `unchanged: true`. The console counts a `(node, store)` pair as pending when a draft exists and
   its preview answers `unchanged: false`. The review shows old → new, who saved it and when, and
   offers "Apply this change" and "Discard" per row. ADR-0262 decision 2's order is unchanged:
   `locale` and `store_profile` first.
5. **A concurrent publish makes a draft stale, never lost.** Any other publish of the node at that
   store (an old screen, a group batch, a release, a rollback) leaves the draft in place. A draft
   whose `base_version_id` is no longer the node's newest version is `stale`. Publishing a stale
   draft is refused `409` with `CONFIG_DRAFT_STALE` unless the body carries `accept_stale: true`,
   which the console sends only after its review has shown the diff against what runs now. Saving
   the draft again rebases it. Two admins editing one node: the later save replaces the earlier,
   and both saves stay in the audit trail.
6. **Audit.** A save is audited as `config.<node>.save`, its `after` marked `published: false` as
   ADR-0323's settings saves are; a discard as `config.<node>.discard`. A publish keeps its
   action, `config.<node>.publish`, and its `after` gains `config_version_id`, and, when it came
   from a draft, `saved_by` and `save_time`. For these nodes this names the version an audit entry
   made, half of the author gap #1864 reported. An author on the version view itself is not
   decided here.
7. **Retention.** A draft is deleted when it is published, discarded, or its store is archived.
   It never expires otherwise; the pending count is the reminder, as ADR-0323 accepts for
   settings. `store_profile` drafts hold the same legal name, address, tax number and contact
   lines the published node holds; the table is classified like `config_trees`, and no draft
   field is logged.
8. **The console.** In the Settings area these nodes save with `publish: false` and leave
   ADR-0262's memory-held class; the 64-entry memory stays only for what a copy or a preset stages
   until those write drafts. The old screens keep publishing directly (ADR-0323 decision 8).

## Consequences accepted

- An additive admin API change: one optional field on seven routes, a `202` answer, three routes,
  one preview field and one refusal token. The OpenAPI document and the console's types are
  regenerated. One additive migration with an upgrade note.
- No `pos-proto`, event, port, permission or protocol change; the edge never sees a draft.
- A draft is per store. Saving at a group writes one draft per member through the per-store route,
  within ADR-0262's 50-store bound.
- Two admins on one node at one store overwrite each other's draft; the audit trail is the record.
- A stale draft needs one more confirmation to apply.
