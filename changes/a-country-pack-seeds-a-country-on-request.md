---
kind: added
---
- **A country's pack seeds the tenant's values for that country, on request.**
  `POST /admin/settings/country-defaults` writes, at the country, each value the pack gives that the
  tenant has not set there, marked with the pack's country, and republishes every store the country
  reaches. `dry_run: true` previews what it would write and which stores it would reach.
  `GET /admin/settings/store-countries` lists each store with the country it published.
  ([ADR-0318](../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md))
