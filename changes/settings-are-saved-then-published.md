---
kind: added
upgrade_note: Additive admin API change, no migration. `PUT /admin/settings` takes an optional `publish` (default `true`) and `DELETE /admin/settings` an optional `publish` query parameter; with `false` the value is saved or cleared after every check and each store it reaches is answered with the new result token `SETTING_PUBLISH_HELD`. `POST /admin/config/preview` accepts the node `settings`. A client that sends neither behaves as before; a client that switches on the result token should treat an unknown one as not published.
---
- **A setting can be saved without being published.** `PUT` and `DELETE /admin/settings` take
  `publish: false`: the value is saved and checked as any write (its notice confirmed at the save),
  each store it reaches answers `SETTING_PUBLISH_HELD`, and the audit entry marks it
  `published: false`. `POST /admin/config/preview` gains the node `settings`, compiled by the same
  code as `POST /admin/settings/publish`, so a saved value shows as pending until a settings
  publish makes it live (ADR-0323).
