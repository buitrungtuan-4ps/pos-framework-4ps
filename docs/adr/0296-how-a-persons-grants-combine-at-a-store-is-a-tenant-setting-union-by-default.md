# ADR-0296 — How a person's grants combine at a store is a tenant setting, union by default

**Status** Accepted 2026-12-23 under the owner's decision (option B); a permissions change,
approved by a human before merge (AGENTS.md §6) · **Owner** @maintainers-security · **Date**
2026-12-23 · Amends [ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
decision 2 · Relates to [ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md),
[ADR-0122](0122-a-store-group-is-a-delivery-cohort.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0272](0272-a-store-moves-to-per-person-permissions-once-it-is-ready-and-the-switch-is-retired.md)

## Context

[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md) decision 3, built and tested:
a person's permissions at a store are the **union** of every assignment that reaches it (the
store's, a store group's, the tenant-wide one), with the highest discount ceiling.
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
decision 2 says the grant at the **most specific** scope that reaches a store decides, and also that
reading an existing assignment as a grant changes nothing. Both cannot hold: someone with a
tenant-wide *Viewer* and a store *Cashier* assignment holds Viewer ∪ Cashier today and would hold
only Cashier under the most-specific rule. Read on the day grants ship, that is a silent loss of
rights.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Two layers: legacy assignments union; most-specific once a person holds one new grant | Keeps "nothing changes until HQ adds a grant" literally | Two rules at once; adding one grant can silently drop a wider legacy right |
| B. **One rule per tenant, chosen by a tenant setting**, union by default, with a preview before switching | No silent change; configurable; the switch is visible and audited | A setting, a preview and two code paths until every tenant switches |
| C. Union everywhere; drop most-specific | No behaviour change, simplest | Narrowing a person at one store means removing their wider grant |

The owner chose **B** (2026-12-23).

## Decision

1. **`grant_resolution` is a field of the tenant**, `GRANT_RESOLUTION_UNION` (the default, and every
   existing tenant's value) or `GRANT_RESOLUTION_MOST_SPECIFIC`. It is not an ADR-0160 setting: no
   store runs it differently, the edge never reads it, and the cloud applies it when it compiles a
   store's roster. Under `UNION` a person holds, at a store, the union of every grant that reaches
   it — exactly ADR-0158 decision 3. Under `MOST_SPECIFIC` only the grants at the most specific
   scope that reaches the store count, and grants at that one scope add up (ADR-0294 decision 2, as
   `pos_core::grant_scope::effective_roles` computes it).
2. **Legacy assignments read as grants** at the scope they name (store, store group, tenant), beside
   the grants HQ adds. One person's grants and assignments are resolved together, under one rule.
3. **Disjoint scopes behave the same under both modes.** Manager of store A and staff of store B:
   at A only the store-A grant reaches, at B only the store-B one, so each mode gives manager at A
   and staff at B. Area manager of region X (a store group) and staff in region Y: the same, unless
   a store belongs to both groups — then the two grants sit at one scope level and add up in both
   modes. The modes differ only where grants at **different** levels reach the same store, such as
   a tenant-wide or country grant and a store grant; there `UNION` adds them and `MOST_SPECIFIC`
   keeps the store's alone.
4. **Switching is an explicit, audited act with a preview first.** `GET
   /admin/people/grant-resolution/preview` lists, for the other mode, every person who would lose a
   permission (directly or with approval) or ceiling at each store, and which. `PUT
   /admin/people/grant-resolution` names the mode and the preview's `preview_digest`; a digest that
   no longer matches the tenant's people is refused, so nobody switches on a stale list. The write
   needs `console.people.manage`, is audited, and republishes every store of the tenant through the
   people republisher. Switching back is the same act.
5. **Console admin scopes come in a later slice.** This record covers store rosters only; a console
   admin's `role` stays deployment-wide until then.
6. **A country scope is read from the store's published locale** (the effective `locale` node's
   country). A store with none is reached by no country grant. When a store's locale changes, its
   roster is republished, as a group membership change does today.

## Consequences accepted

- No existing person loses a right when grants ship: every tenant starts at `UNION`.
- A tenant's rosters can still narrow by scope once HQ, having read the preview, chooses
  `MOST_SPECIFIC`.
- Two resolution paths live in the compiler until every tenant has chosen; both are tested against
  the same roster fixtures, and a property test holds `UNION` to the pre-grant compile.
- Additive: a `grants` table and a tenant field (migration 0118), new admin routes with declared
  permissions; no event, `pos-proto` type or published node changes shape.
