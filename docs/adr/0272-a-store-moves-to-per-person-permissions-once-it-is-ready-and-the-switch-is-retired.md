# ADR-0272 — A store moves to per-person permissions once it is ready, and the switch is retired

**Status** Accepted 2026-12-10 under the owner's approval of UX Phase 5 · **Owner** @maintainers-architecture ·
**Date** 2026-12-10 · UX Phase 5 · Extends
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md) (Rollout) and
[ADR-0266](0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md) ·
Relates to [ADR-0070](0070-people-and-access.md), [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0189](0189-a-store-runs-a-package-version-hq-pins.md)

## Context

ADR-0158 made the till decide every act with the signed-in person's own permissions, behind a
rollout switch, `permissions.enforced`: on for stores created after it, off for the stores that
existed. It called the switch temporary. ADR-0266 kept it that way and said that removing it needs
its own record. The owner has now asked for every store to check each person's permissions, and
for the switch to stop being something anyone can turn off. Who may do what at the till is a
security rule, so it is fixed, not configuration.

Three things stand in the way:

- **AGENTS.md forbids removing a published setting.** The key, its values and its scopes are held
  by the settings snapshot, and an older edge reads the field.
- **A store turned on before its roles are right locks its staff out mid-service.** A person who
  holds no role can do nothing; an act held only with approval needs somebody who holds it directly.
- **Today the switch is an ordinary setting.** Anyone who may publish configuration can turn it on
  or off at any scope, in the Settings form or with `PUT /admin/settings`, with no check.

## Options considered

1. **Turn the register default to `true`.** Every store that sets no value starts enforcing on
   upgrade, ready or not. Rejected: that is the lock-out the switch exists to prevent.
2. **Turn a store on automatically once the readiness read is clean.** Nobody chooses the moment,
   so a store can start enforcing in the middle of a Friday service because HQ fixed a role.
   Rejected.
3. **The owner moves each store, only when the cloud finds it ready, through its own route; the
   setting is deprecated and no longer written any other way; a recorded pause is the way back.**
   Chosen.

## Decision

1. **`permissions.enforced` is deprecated, not removed.** The register keeps its key, values,
   scopes, default (`false`) and new-store value (`true`), and its summary says it is deprecated.
   The `permissions` node keeps `enforced`, the edge keeps reading it, and
   `GET /admin/settings/effective` and the readiness read still report it. Values already written
   stay and are honoured.
2. **It is written only through its own routes.** `PUT` and `DELETE /admin/settings` refuse the key
   at every scope with `WRITTEN_THROUGH_ITS_ROUTE`, as they refuse `package.chosen_version_id`
   (ADR-0189). The new-store presets (`POST /admin/settings/presets`) still give a new store `true`;
   the console calls them only for a store the wizard has just created, which has nobody to lock
   out. The console never offers the key as a setting: not in Settings, not in a copy, not as an
   undo in the settings history.
3. **A store is ready when nobody on its roster would be stuck.** The readiness read
   (`GET /admin/stores/{store_id}/permissions/readiness`) gains, additively:
   - `uncovered`: each everyday (low-risk) permission a store decides that no role held at the store
     grants, directly or with approval — an act nobody there could do;
   - `without_approver`: each permission some role there holds only with approval that no role there
     holds directly — an act nobody there could approve;
   - `ready`: at least one active role is held at the store, `people_without_role` is 0, and both
     lists are empty.

   A role's own gaps (`missing`) stay information, not a block: a cashier is meant to lack the
   paid-bill void. What each person needs is the owner's statement, made through their roles; it is
   never guessed from what anybody did at the till, because reading behaviour would be monitoring
   staff (ADR-0070). The read compares roles with the catalogue and nothing else.
4. **The owner or an admin moves a store, in the console.**
   `POST /admin/stores/{store_id}/permissions/enforce` writes `true` at the store's own scope and
   republishes the store's settings, as a settings write does. It needs `console.people.manage`. It is
   refused with `PERMISSIONS_NOT_READY` (409) unless the read in decision 3 is `ready`, computed by
   the cloud at the moment of the call. It is audited as `permissions.enforce`. A store already
   enforcing is written again, which changes nothing.
5. **The console shows what is left for a store that is not ready.** The readiness panel says
   whether the store checks each person's permissions. If it does not, it lists what blocks it —
   people without a role, acts nobody can do, acts nobody can approve — each with a link to People,
   then each role's own gaps. **Bật kiểm tra quyền từng người** is offered only when the store is
   ready, with a confirmation that says staff will be refused what their role does not grant.
6. **The way back is a recorded pause, not a database edit.**
   `POST /admin/stores/{store_id}/permissions/pause` writes `false` at the store's own scope and
   republishes it, needs `console.people.manage`, and is audited as `permissions.pause`. The console
   offers **Tạm dừng kiểm tra quyền** on an enforcing store, behind a confirmation, and afterwards
   shows the store as not checking, with what is left and the button to move it again. A pause is
   for a store that turns out not ready; the usual fix is the role, applied from People, which an
   online store receives within seconds.
7. **The edge does not change.** It already decides every command from the node and stays the
   authority: the console's buttons and the till's hiding are conveniences. The store-wide path it
   keeps for a store that does not enforce is removed by a later record, once no store runs `false`.

## Consequences accepted

- Two additive admin routes, three additive fields on the readiness read, two audit actions and a
  refusal on the generic settings routes for one key. No migration, event, port, permission or
  `pos-proto` type change; the settings snapshot does not change.
- **Upgrade note.** A script or console that wrote `permissions.enforced` with `PUT` or
  `DELETE /admin/settings` is refused (`WRITTEN_THROUGH_ITS_ROUTE`) and uses the enforce or pause
  route. No store's value changes on upgrade: a store that enforced keeps enforcing, and one that
  did not keeps its value until the owner moves it.
- Stores move one by one. Until the last one does, the edge's store-wide path stays, and the console
  is how HQ sees which stores are left.
- A store that is offline when a pause is sent keeps enforcing until it reconnects. The readiness
  gate is what keeps that from mattering; a manager holding an act directly can still approve it.
- A store already at a broader-scope `true` is moved by that value; a pause still wins at the store's
  own scope.
