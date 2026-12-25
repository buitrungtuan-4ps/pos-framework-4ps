---
kind: changed
upgrade_note: New optional `[guest_qr]` table in `cloud.toml`, with `menu_cache_entries` (default 1024, 0 to 100000). Nothing to set for an existing deployment.
---
- **The guest's QR page is revalidated rather than downloaded again** (ADR-0316). The menu and the
  page's files carry an `ETag` and answer `304` when nothing changed; built menus are cached per
  replica. An open page re-reads the menu every `qr.menu_refresh_secs`, when it is shown again and
  after a refused send, so a dish sold out at the till greys out or leaves the menu without a
  reload, and an order line for it says so and holds the send until it is taken off.
