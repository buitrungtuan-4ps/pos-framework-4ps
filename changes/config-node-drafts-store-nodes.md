---
kind: added
---
- **A store's locale, legal identity and capability flags can be saved without publishing too.**
  `PUT /admin/config/locale`, `/store-profile` and `/capabilities` take `publish: false`, as
  channels, tender, QR and vendors already do. Their drafts publish through
  `POST /admin/config/drafts/publish` by the route's own checks (a locale draft that moves the
  store to another country republishes its settings), and `POST /admin/config/preview` with
  `draft: true` previews them. Archiving a store deletes its drafts (ADR-0331).
