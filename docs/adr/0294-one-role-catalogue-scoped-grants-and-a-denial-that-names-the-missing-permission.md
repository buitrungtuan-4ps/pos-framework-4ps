# ADR-0294 — One role catalogue, grants with a scope, and a refusal that names the missing permission

**Status** Accepted 2026-12-23 on the owner's written approval of the pull request (Phase 11, 2026-12-23); a permissions
change, approved by a human before merge (AGENTS.md §6) · **Owner**
@maintainers-security · **Date** 2026-12-23 · Extends [ADR-0067](0067-multi-admin-console-rbac.md),
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md),
[ADR-0266](0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md) and
[ADR-0287](0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
· Relates to [ADR-0070](0070-people-and-access.md), [ADR-0122](0122-a-store-group-is-a-delivery-cohort.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0177](0177-openapi-is-the-route-map.md)
**Amended by** [ADR-0296](0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md) — whether the most specific scope decides is a tenant setting, union by default

## Context

The owner asked (2026-12-23) that every configuration carry a permission, that a full standard set
of roles ship built in (Super Admin, Admin, Country Manager, Branch Manager, Store Manager, Store
Leader, Store Cashier, Store Service, …), that anything added later come with its permission, and
that a refusal say clearly which permission is missing. He also asked whether the API should be
granted "by auth or by account". The audit (`GAPS-AY.md` §P) found:

- **Two catalogues, both compile-forced.** The console's 25 permissions and four fixed roles
  (Owner, Admin, Ops, Viewer; ADR-0067), and the store's permission catalogue with six role presets
  (owner, manager, supervisor, cashier, server, cook; ADR-0158, ADR-0266). `/v1` and store-box
  credentials use a third list, key scopes (`place_orders`, `read_rollups`, …; ADR-0037).
- **Declared on routes, not on configuration.** Every console route but ten self-service ones
  (sign-in, own sessions, TOTP) declares `x-permission`, and a test holds it to the handler's
  check; every `/v1` and store-box route names its scope. 37 edge `GET` routes (settled bills,
  shifts, custom records, …) need only a signed-in person. No setting and no config node declares a
  permission: every setting is written under `console.config.publish`.
- **No country or area scope.** A store person's role is assigned at a store, a store group or the
  tenant; a console admin's role is deployment-wide.
- **Refusals do not name the permission.** The console answers `403 PERMISSION_DENIED`
  "insufficient permissions"; the edge puts the id only in an English body; the till says "Your
  role is not allowed to do this."

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Document the two catalogues and stop | No work | The owner's standard set, scopes and clear refusals are not met |
| B. **One catalogue of roles as seeded data over the two compile-forced permission lists; grants with a scope; CI-enforced declarations; a structured refusal** | Builds on what is there; permissions stay code, roles stay editable data; additive | Several slices; a migration for grants; a console screen for scoped roles |
| C. A policy engine (OPA, Cedar) and an external identity provider | Expressive policies | New infrastructure (ADR needed per dependency); offline edge cannot call it; two sources of truth |

Option **B**.

## Decision

1. **Permissions stay code; roles are seeded data.** A permission exists only as an entry in its
   compile-forced catalogue (`console_rbac.rs`, `pos-core::permission`), with its default roles, an
   English description and the translation key `permission.<id>`. A role is a row that HQ may
   rename or change. The standard set is seeded for every tenant, idempotently (ids derived as
   ADR-0158 does), and is the same set in every deployment:

   | Standard role | Built on | Default scope |
   |---|---|---|
   | Super Admin | console Owner | platform (the deployment) |
   | Admin | console Admin | tenant |
   | Country Manager | console Ops + store manager's grants | country |
   | Branch (Area) Manager | console Ops + store manager's grants | store group |
   | Store Manager | store preset manager | store |
   | Store Leader | store preset supervisor | store |
   | Store Cashier | store preset cashier | store |
   | Store Service | store preset server | store |
   | Kitchen | store preset cook | store |
   | Viewer (auditor) | console Viewer | tenant |

   The four console roles and six presets keep their tokens and ids; the new rows add Country and
   Branch Manager. No parallel system: a role grants console permission ids, store permission ids,
   or both.
2. **A grant is (principal, role, scope).** Scope is `GRANT_SCOPE_PLATFORM`, `_TENANT`, `_COUNTRY`
   (ISO 3166-1 alpha-2), `_STORE_GROUP` or `_STORE`, with `GRANT_SCOPE_UNSPECIFIED` refused. A
   country reaches the stores whose published locale names it; a store group, its members. At a
   store, the grant at the **most specific** scope that reaches it decides; grants at the same
   scope add up. The cloud resolves it at every request; the edge receives each store's resolved
   roster as today (ADR-0158), so it stays offline-capable. An existing admin's `role` reads as a
   platform grant, an existing assignment as the same scope it names: nothing changes until HQ adds
   a grant.
3. **Everything declares its permission, and CI fails when one does not.**
   - Routes: as today for `/admin`, `/v1` and store-box routes. The ten self-service console
     routes declare `x-permission: "self"`. Each edge route declares `x-permission` or
     `x-any-signed-in-person` with a one-line reason; the 37 reads are reviewed one by one (settled
     bills and shift totals move under `reports.takings.view`).
   - Settings: each register entry gains a `permission` (default `console.config.publish`; a
     security setting names its own, `permissions.enforced` → `console.people.manage`). The
     settings write checks it. `docs/snapshots/settings.txt` carries it.
   - Config nodes: each node kind declares the permission its publish needs.
   - `cargo xtask permissions-declared` fails on any route, setting or node without one, and the
     permissions snapshot refuses a removal, as today.
4. **A refusal names the missing permission.** Every `403` is `PERMISSION_DENIED` with, additively
   on `ErrorBody`, `missing_permission` (the id, e.g. `console.config.publish`) and
   `missing_permission_label_key` (`permission.<id>`). The edge sends the same two as headers beside
   its reason header. The console and the till show "You need: <label>. Ask someone who holds it."
   in en, vi and ja, never the raw id alone. A refusal is audited without personal data.
5. **An API key is a service account.** A key is a principal of its own, not a person: it holds
   grants from the same catalogue with a scope (tenant, country, store group, store), and a route
   checks people and keys the same way. Today's scopes map one-to-one onto permission ids
   (`read_rollups` → `api.rollups.read`, …) and stay accepted. Machine-to-machine stays an API key
   (hash stored, shown once, network pin, rotation with overlap: ADR-0280, ADR-0287). OAuth 2.0
   client credentials (RFC 6749 §4.4, short-lived tokens) is recorded as the next step for a partner
   that requires it. Acting for a person (a partner app that signs a manager in) would be OAuth 2.0
   authorization code with PKCE, the token carrying that person's grants; not built now. Every key's
   act is audited and its `403` names the permission as for people.

## Consequences accepted

- Additive only: new columns, tables and fields; a migration for grants; `pos-proto` gains two
  optional `ErrorBody` fields (a protocol-minor change). No role, permission, route or token is
  removed or renamed; snapshots change only through their generators.
- Built in small slices, each in the human-review class: seeding, scope resolution, the CI check,
  the refusal shape on cloud, edge, till and console, then the console screen for scoped grants.
- A country scope depends on the store's published locale; a store with none is reached only by
  tenant and narrower grants.
- OAuth flows stay a documented option until a partner needs them.
