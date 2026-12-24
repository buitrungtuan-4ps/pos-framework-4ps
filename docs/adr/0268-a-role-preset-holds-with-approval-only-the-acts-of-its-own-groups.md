# ADR-0268 — A role preset holds with approval only the acts of its own groups

**Status** Accepted 2026-12-09 under the owner's approval of UX Phase 4 · **Owner** @maintainers-architecture ·
**Date** 2026-12-09 · UX Phase 4 ("Sẵn sàng đa quốc gia") · Amends
[ADR-0266](0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md) decision 2 ·
Relates to [ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md)

## Context

ADR-0266 gives each of the six role presets what the permission catalogue says: a permission the
role is a default for is granted directly, and **every other PIN-flagged permission is granted with
approval**. The till's menu shows a screen to whoever holds one of its acts, even with approval
(Phase 3, AJ-1), which is right: such a person does the act with a manager's PIN beside them.

The rule reaches too far for a role that works in one corner of the store. The Bếp (cook) preset
holds three permissions directly (`sales.ticket.bump`, `sales.item.mark_unavailable`,
`inventory.waste.record`) and twelve with approval, among them `billing.bill.void_settled`,
`billing.refund.issue`, `cash.drawer.open_no_sale` and `cash.shift.manage_other_till`. So a cook's
bar shows Hôm nay and Ca (REPORT §15, aj-01b), and a cook can open a cash drawer or void a paid bill
whenever a manager types a PIN at the kitchen board. A cook needs neither. The Phục vụ (server)
preset has the same reach into the drawer.

## Options considered

1. **Leave the rule; HQ edits the Bếp preset.** HQ can, and still may. But every new tenant would
   start with a cook who sees the money screens, and each tenant would have to find that out.
2. **A hand-written list per preset.** Exact, but it is a second catalogue beside `default_roles`,
   and every new permission would need a decision in six places.
3. **Approval only within the groups the role already works in** (chosen). The catalogue already
   puts every permission in one `PermissionGroup` (Sales, Billing, Cash & shifts, Menu & inventory,
   Reports, Store administration, Cloud administration). A role that holds nothing in a group is not
   a role that does that group's work, with or without a PIN.

## Decision

1. **A preset's grants**, as `starting_role_grants` computes them for a role:
   - a permission the role is a default for is granted **directly**, as before;
   - a PIN-flagged permission it is not a default for is granted **with approval only when the role
     holds a direct grant in the same `PermissionGroup`**;
   - anything else is not granted.
2. **What changes**, from today's catalogue:

   | Preset | With approval, before | With approval, after |
   |---|---|---|
   | HQ, Quản lý cửa hàng | none | none |
   | Giám sát | 7 | 6: `admin.kiosk.exit` goes |
   | Thu ngân | 12 | 11: `admin.kiosk.exit` goes |
   | Phục vụ | 12 | 8: the three `cash.*` acts and `admin.kiosk.exit` go |
   | Bếp | 12 | 1: `sales.line.void_fired` only |

   A cook's bar is then the kitchen and the pass. A server keeps every billing act with approval and
   no longer sees Ca. Leaving a kiosk needs a person who holds `admin.kiosk.exit` themselves.
3. **It reaches only presets written from now on**: a new tenant's starting roles, and the presets
   `POST /admin/role-presets` adds. A preset already written is an ordinary role (ADR-0266 decision
   4), so nothing rewrites it. HQ changes an existing Bếp role in People, as with any role.
4. **It is data, not navigation.** The till's menu still keys on permission ids; no screen names a
   role, and no code reads a preset's name.

## Consequences accepted

- No migration, route, event, port or `pos-proto` change, and no permission snapshot change: the
  catalogue is not touched, only what a preset is given from it.
- A tenant created before this keeps the roles it has. The changelog says so, with an upgrade note.
- A new permission is reached by a preset with approval only if its group is one the role works in.
  A permission whose group no role but the owner and manager works in is reached by nobody else
  until HQ grants it.
