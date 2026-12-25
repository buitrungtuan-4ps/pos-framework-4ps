# ADR-0326 — The `settings` node is previewed, not batch-published

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal v2 (decision
D-13), which this record keeps; it corrects how decision 2 of ADR-0323 reaches it · **Owner**
@maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0323](0323-settings-are-authored-then-published.md) decision 2 · Relates to
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md),
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md),
[ADR-0125](0125-a-release-is-one-decision-many-writes.md)

## Context

ADR-0323 decision 2 adds the node `settings` to `POST /admin/config/preview` and says the node "joins
the registry that the preview and a group's batch publish share". Building it showed that the shared
registry is the wrong home:

- The batch publish and a release (ADR-0125) write each node onto a store's **Store** layer of the
  config tree. Authored settings are not a Store-layer node: they live at their own scope (tenant,
  group, store) and are compiled into the tree by `POST /admin/settings/publish` (ADR-0246
  decision 1).
- A release records its writes when it is scheduled. A `settings` entry in a release would freeze the
  compiled settings at that moment, while ADR-0246 decision 1 says the published tree is always
  compiled from the authored values when it is published.

## Options considered

1. **Put `settings` in the shared registry, as ADR-0323 says.** The batch publish and releases would
   need a special case that does not write the Store layer, and a release would carry stale settings.
2. **Make `settings` a preview-only node.** The preview compiles it through the same function the
   settings publish uses. The console applies a pending `(settings, store)` pair with
   `POST /admin/settings/publish` for that store, in the same «Xem & áp dụng» as the other nodes.

## Decision

**Option 2.**

1. `POST /admin/config/preview` accepts `settings`. It is compiled by the function
   `POST /admin/settings/publish` writes with, so the preview cannot drift from the publish.
2. `settings` is **not** in the registry that the batch publish and releases use. That registry keeps
   its 13 nodes.
3. The console's «Xem & áp dụng» applies every pending `(settings, store)` pair at the scope with
   `POST /admin/settings/publish`, one store at a time, after `locale` and `store_profile`.
   Applying at a store group therefore still carries the group's pending settings, as ADR-0323
   decision 3 requires.
4. Everything else in ADR-0323 stands.

## Consequences accepted

- A release cannot schedule settings. A scheduled settings change stays what it is today: a setting
  saved and then published at the time someone chooses.
- The console makes one settings publish per store in the scope. This is bounded by the preview's
  existing limit of 50 stores per scope.
- No route, permission, event, `pos-proto` or migration change beyond ADR-0323.
