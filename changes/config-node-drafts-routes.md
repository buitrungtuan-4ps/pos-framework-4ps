---
kind: added
---
- **Channels, tender, QR guardrails and vendor policies can be saved without publishing.** Their
  `PUT` routes take `publish: false`, which saves a draft after every check a publish runs.
  `GET`/`DELETE /admin/config/drafts` list and discard a store's drafts, and
  `POST /admin/config/drafts/publish` publishes one, refused with `CONFIG_DRAFT_STALE` when the node
  was published since unless `accept_stale` is sent. `POST /admin/config/preview` takes
  `draft: true`. The node publishes' audit entries now name the version they made (ADR-0331).
