---
kind: added
upgrade_note: "`SettingScope` gains `SETTING_SCOPE_COUNTRY` (additive), and every store-wide setting in `docs/snapshots/settings.txt` gains its scope line. Nothing changes until a value is written at a country: the edge receives resolved values as before. `TenantLayout::load`, `permissions_readiness_router`, `store_lan_router` and `rollback_settings` take the configuration store, and `ConfigTreeStore` is `Sync` with a defaulted `published_countries`."
---
- **A setting may be written for a country.** `PUT /admin/settings` takes
  `SETTING_SCOPE_COUNTRY` with an ISO 3166-1 alpha-2 code: the value reaches the tenant's stores whose
  published `locale` names that country. A store runs the store's value, then its store groups',
  then its country's, then its brand's, then the tenant's. A code no store has yet is accepted and
  waits for the first store there; a malformed one is refused with `scope_id` `INVALID_FORMAT`.
  ([ADR-0318](../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md))
