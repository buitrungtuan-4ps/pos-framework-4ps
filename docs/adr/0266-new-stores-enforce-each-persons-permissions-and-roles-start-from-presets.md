# ADR-0266 — New stores enforce each person's permissions, and roles start from presets HQ can edit

**Status** Accepted 2026-12-08 under the owner's approval of UX Phase 3 · **Owner** @maintainers-architecture ·
**Date** 2026-12-08 · UX Phase 3 ("Máy bán hàng theo vai trò") · Extends
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md) · Relates to
[ADR-0070](0070-people-and-access.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)

## Context

The owner decided for UX Phase 3 that new stores run per-person permissions by default, with role
presets, and that existing stores keep what they run until HQ turns it on. Half of this exists.
ADR-0158 gave `permissions.enforced` the new-store value `true`, which the wizard writes through
`POST /admin/settings/presets`; the register's default stays `false`, so no existing store changed.

The other half does not exist:

- **Presets only reach new tenants.** A tenant gets six starting roles when it is created. Pizza 4P's
  tenant is older than that, so its roles are hand-made English duplicates ("Cashier" beside
  "Thu ngân (demo)", ux-hq finding 25).
- **HQ cannot add the presets later.** Nothing offers them after the tenant is created.
- **An enforced store with nobody assigned sells nothing.** The "Mở cửa hàng" checklist still marks
  "Nhân sự" ✓ on a brand-new store, because the `permissions` node exists.

## Options considered

1. **Turn the register default to `true`.** Every store that sets no value would start enforcing on
   upgrade. That breaks the owner's "existing stores are unchanged". Rejected.
2. **A fixed set of built-in roles the till knows by name.** This goes against ADR-0158 option B and
   the standing condition that configuration is never hardcoded. Rejected.
3. **Keep the new-store value. Publish role presets HQ adds as ordinary role templates. Make the
   checklist check the roster.** Chosen.

## Decision

1. **New stores enforce, existing stores do not change.** A store the console creates runs
   `permissions.enforced = true`, as ADR-0158 set it. The register's default stays `false`. HQ turns
   an existing store on in the settings, after the readiness check (ADR-0158 Rollout). The wizard
   says that the new store checks each person's permissions.
2. **Six presets, one per built-in role, named for the chain.** They are HQ (owner), Quản lý cửa hàng
   (manager), Giám sát (supervisor), Thu ngân (cashier), Phục vụ (server) and Bếp (cook).
   - Each preset grants what the catalogue's `default_roles` say, as the starting roles do today:
     - a permission the role is a default for is granted directly;
     - any other PIN-flagged permission is granted with approval;
     - nothing else is granted.
   - The names are console copy (`people.startingRole.*`). English names them HQ, Store manager,
     Supervisor, Cashier, Server and Cook.
3. **The cloud publishes the presets, and HQ adds the missing ones.**
   - `POST /admin/role-presets` adds, to the caller's tenant, each preset the tenant lacks, named in
     the request's language.
   - It is idempotent. A preset's id is derived from the tenant, as for the starting roles, so a
     preset already there, even renamed or changed, is kept.
   - It also skips a preset whose name a role of the tenant already has, archived or not (trimmed,
     ignoring case). A name is unique within a tenant, and HQ does not get a second "Thu ngân". The
     answer lists what was added, kept or skipped.
   - It needs the permission that creating a role needs, and it is audited as `role.seed`.
4. **A preset is an ordinary role from the moment it is written.** HQ renames it, changes its lists,
   archives it, or makes new roles beside it. No code reads a role's name or a preset's id:
   - the edge decides by permission ids;
   - the till's menu shows what the signed-in person's permission ids allow (Phase 3, AJ);
   - the console assigns presets to people with the assignment form that already exists, at a
     store, a store group or every store.
5. **The checklist's "Nhân sự" row is ✓ only when somebody at the store holds a role there.** It
   reads the store's roster, any assignment that reaches the store, and an active person holding an
   active role. A `permissions` node alone is no longer enough. The row stays read-only (ADR-0262
   decision 5).

## Consequences accepted

- An additive admin route and its snapshot. No migration, event, port or `pos-proto` change.
- Tenants created from now on name two starting roles differently ("HQ", "Quản lý cửa hàng").
  Existing roles are never renamed, so this needs an upgrade note.
- A tenant that already has a role of a preset's name in another spelling ("Thu ngân (demo)") still
  gets the preset. HQ archives the one it does not want; the cloud does not guess.
- The rollout switch is still temporary, as ADR-0158 says. Removing it needs its own record, once
  every store enforces.
