# ADR-0306 — Config history lives in its own table, and an up-to-date poll reads only the head

**Status** Accepted 2026-12-25 under the owner's decision 3-A ("history moves to its own table and
store polls get cheap") · **Owner** @maintainers-cloud · **Date** 2026-12-25 · Amends
[ADR-0033](0033-config-tree.md) (its "Landed since: persistence" bullet: one `jsonb` document per
tree; and the retained depth) · Relates to [ADR-0039](0039-config-delivery.md),
[ADR-0069](0069-audit-trail.md), [ADR-0095](0095-conditional-writes-for-collections.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md),
[ADR-0195](0195-the-cloud-wakes-a-store-to-pull-its-config.md), [ADR-0017](0017-migrations.md)

## Context

A store's config tree is one `config_trees` row whose `state` holds the four layers **and every
version ever published**, each with its whole effective document. `ConfigTree::publish` appends and
nothing trims, although ADR-0033 says the cloud keeps 20. Every store poll (`GET
/sync/stores/{id}/config`, every 30 s) loads and parses that whole row, even when the store already
holds the current version, which is almost always. Measured on PostgreSQL 16 with 31 KB documents
(round-2 capacity work): 2.4 ms per load at 20 versions, 17 ms at 100, 94 ms at 500, so about 42
loads/s against the ~33 polls/s that 1,000 stores need. A publish to 1,000 stores rewrites 1,000
growing rows, and the fleet list extracts the head id from each whole row.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Trim `history` to K inside the row | Smallest change | Caps console rollback and audit depth at K; the poll still parses K documents; a publish still rewrites them |
| B. **History in its own table keyed by `(tree, seq)`; the row keeps the layers and the head; the poll compares the held version with the head first** | Poll cost no longer depends on history; a publish writes one new version row; retention is a separate, configurable choice | A migration and a backfill; a few more reads on the console's history routes |
| C. B plus an HTTP `ETag`/`If-None-Match` on the poll | Standard HTTP shape | The poll already sends `held_version`, which is exactly that precondition; a second one changes the wire and the edge for nothing |

Option **B**.

## Decision

1. **Two tables.** `config_trees` keeps one row per `(tenant, store)` with the four layers and *K*,
   plus three new columns: `head_version_id` (the current version, or null before the first
   publish), `head_seq` (how many versions the tree has published) and `node_versions` (each node
   name with the newest version that named it, the console's "which node is stale" read).
   `config_tree_versions` holds one row per published version: `(tenant_id, store_id, seq)` primary
   key, `version_id` unique per tree, the effective document and the node names it wrote. Both are
   RLS-isolated by tenant exactly as `config_trees` is.
2. **A publish writes one version row.** A save inserts only the versions the table does not hold
   yet, numbers them after `head_seq`, folds their node names into `node_versions`, moves the head
   and writes the layers, in **one transaction** that still applies only if the row is at the
   `xmin` the caller read (ADR-0095). The ADR-0195 wake still fires after commit, and only then.
3. **What a load returns.** `ConfigTreeStore::load` returns the layers, *K* and, in `history`,
   **the current version alone**: every write composes on the layers and reads only the current
   version, so a publish reads one document, not the history.
4. **The store poll reads the head first.** The cloud reads `head_version_id`; when it equals the
   `held_version` the store sent (or nothing is published yet) the answer is `up_to_date`, and no
   document is read. A store that is behind is answered from `load_for_sync`, whose `history`
   holds the current version and, when the table still keeps it within *K* of current, the held
   one: the engine's unchanged snapshot-or-delta rule then sends a delta from it, or a snapshot when
   it is absent, exactly as before. Nothing on the wire changes: `held_version` already is the
   conditional read, so `pos-proto`, the edge and `PROTOCOL_VERSION` are untouched.
5. **The console reads history from the table.** The version list, one version's document, the
   node dates and a rollback each have their own read on `ConfigTreeStore` (default methods built
   on `load`, so an in-memory store needs nothing new). A rollback restores the version it reads,
   so ADR-0069's rollback reaches every retained version, not only the newest K + 1.
6. **Retention is a setting: `config_history.versions_kept`.** A whole number in the settings
   register, applied by the cloud whatever release a store runs, written at the tenant, a brand, a
   store group or a store (ADR-0160 decision 3). On each publish the cloud deletes the versions
   older than the newest `max(versions_kept, K + 1)`, reading the value from the document being
   published, so it never cuts below what a delta needs. Bounds 21–10,000, so no value can break a
   delta at the default *K* of 20. **Default 100**, not ADR-0033's 20: ADR-0033's figure was the
   delta depth *K* (kept at 20), which also had to be the retained depth only because both lived in
   one array; today nothing is trimmed and the console lists every version, so 20 would cut
   rollback to as little as one busy day, while 100 costs disk only (about 100 compressed documents
   per store) and nothing on the poll. The register has no country scope; a country that needs a
   different figure seeds it for new stores through its pack (ADR-0183).
7. **Migration `0124`, forward-only and additive.** It creates the table and the columns, copies
   every version of every row into the table in publish order, fills the three columns, and removes
   the `history` key from `state` in the same transaction, so no row is left large. Nothing is
   deleted that is not first copied. A `pos_cloud` older than this release reads a migrated tree as
   never published; per ADR-0017 the way back is restoring the backup taken before the upgrade.
8. **The fleet list reads `head_version_id`** instead of extracting the last history entry from each
   whole row.

## Consequences accepted

- The poll's cost is one primary-key read of a small row whatever the history length; a behind store
  costs a load of at most two documents.
- A publish to *N* stores writes *N* tree rows (layers only) and *N* version rows; the rows no longer
  grow with every publish.
- Console history is bounded by `versions_kept`; a version older than that can no longer be listed,
  diffed or rolled back to. Its audit entries stay in the audit log.
- `ConfigTreeState.history`, as a store loads it, now holds the current version (and, for a poll,
  the held one), not all versions; code that needs more uses the store's history reads.
- *K* itself is still `DEFAULT_K` per tree, as ADR-0033 left it; making it a setting is a separate
  decision.
- The `ConfigTreeStore` seam (in `pos-cloud-config`, not `pos-ports`) gains default methods; its
  PostgreSQL implementation is held to them by the adapter's integration suite.
