---
kind: changed
upgrade_note: "Migration 0128 adds `config_tree_versions` and three columns on `config_trees`, copies every stored configuration version into the new table and removes `history` from each `config_trees.state` in the same transaction (ADR-0306). Take a backup first: a `pos_cloud` older than this release reads a migrated store as never published, and the way back is restoring that backup (ADR-0017). From the first publish after the upgrade each store keeps its newest `config_history.versions_kept` versions (default 100) and older ones are deleted. Nothing changes on the wire or at the edge."
---
- **A store's configuration poll no longer reads its history.** Each published version is a row of
  its own; a store already holding the current version is answered from one small row, and a
  publish writes one version rather than rewriting the store's whole history (ADR-0306). The
  console's version list, comparison and rollback reach every version the store keeps.
