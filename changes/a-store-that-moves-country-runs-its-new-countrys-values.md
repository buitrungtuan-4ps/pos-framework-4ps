---
kind: added
upgrade_note: "`config_locale_router` takes `(config_trees, Option<Arc<dyn SettingsRepublish>>)` in place of `config_trees`; `pos_cloud::settings_republish` is new. No wire, migration or permission change."
---
- **A store that moves country runs its new country's values.** A locale publish that changes or
  first sets a store's country republishes the store's settings in the same request, so values
  written for its old country stop reaching it and its new country's start. New-store values no
  longer copy a pack's value over one the tenant wrote for the store's country.
  ([ADR-0318](../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md))
