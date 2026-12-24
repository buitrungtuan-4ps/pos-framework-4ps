---
kind: added
upgrade_note: Migration 0118 adds the `grants` and `tenant_grant_resolution` tables; it is additive and every existing tenant reads as `GRANT_RESOLUTION_UNION`, so no store's roster changes until HQ adds a grant. Three console routes are added under the existing `console.people.read` and `console.people.manage` permissions; no permission is added or removed.
---
- **HQ can give a person a role at a scope: the tenant, a country, a store group or one store.**
  `POST /admin/grants` grants it and publishes the roster at once to every open store it reaches (a
  country's by the store's published locale), `DELETE /admin/grants/{grant_id}` revokes it and keeps
  who did and when, and `GET /admin/grants` lists them. A store's roster now counts its people's
  grants beside their assignments, combined by the tenant's grant resolution, which is union, as
  before, for every tenant (ADR-0296).
