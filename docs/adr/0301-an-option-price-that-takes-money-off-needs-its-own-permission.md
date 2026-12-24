# ADR-0301 — An option price that takes money off needs its own permission

**Status** Accepted 2026-12-24 under the owner's decision (option 1b); a permissions change,
approved by a human before merge (AGENTS.md §6) · **Owner** @maintainers-security · **Date**
2026-12-24 · Amends [ADR-0291](0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
(its consequence "negative `ITEM_PLUS_AMOUNT` needs no new permission") · Relates to
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md),
[ADR-0067](0067-multi-admin-console-rbac.md)

## Context

An option may take money off its line: "No cheese: −10,000 ₫" is `ITEM_PLUS_AMOUNT` with a negative
`price_amount`, and "−10 %" is `ITEM_PLUS_PERCENT` with a negative `price_bps`, on the option or on one
item's override (ADR-0291 decision 3). `FIXED` is refused below zero, and a line that its options
would take below zero is refused (`RepriceError::BelowZero`). Today anyone holding
`console.catalog.manage` can author such a figure. The owner decided (2026-12-24, option 1b) that a
negative option price stays allowed but needs a dedicated permission, and that, as everywhere
(ADR-0294 decision 4), a refusal names it.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep ADR-0291's rule | No work | Not the owner's decision |
| B. **A console permission for an authored negative figure, checked on the group write** | Decided where the author is; independent of channel prices; legacy figures untouched | One more catalogue entry; the console has to know what was stored |
| C. Gate on the resolved price being below zero on some channel | Matches "the guest pays less" | Depends on placement prices that change later; known only at compile, far from the author |

Option **B**.

## Decision

1. **The permission.** `console.catalog.negative_option_price`, "Set an option price that takes money
   off", in the console catalogue (`console_rbac.rs`) with label key `permission.<id>`. Default roles
   **Owner and Admin**, so the standard roles Super Admin and Admin hold it; Ops (Country and Branch
   Manager) and Viewer do not.
2. **What it covers.** A *negative figure* is `ITEM_PLUS_AMOUNT` with `price_amount` < 0 or
   `ITEM_PLUS_PERCENT` with `price_bps` < 0, on an option or on an assignment's override (its own mode,
   else the option's). It is the authored figure, not a channel's resolved price.
3. **The check.** `POST`/`PATCH /admin/catalog/modifier-groups` still require `console.catalog.manage`.
   After the `422` shape checks, a write that carries a negative figure the stored group does not carry
   at the same place (the option's item, or the assigned item and option) with the same mode and value
   also requires the new permission; without it the write is refused `403 PERMISSION_DENIED` with
   `missing_permission: "console.catalog.negative_option_price"` and its label key, and nothing is
   stored. A draft quote (`POST /admin/catalog/quote/drafts`) stores nothing and is not gated.
4. **What does not need it.** A negative figure already stored keeps compiling, publishing and pricing
   as before. A write that keeps each stored negative figure as it is (a rename, an archive, a reorder,
   another option's price, preselection, quantity) and one that removes a negative figure or raises it
   to zero or more need only `console.catalog.manage`. Changing −10,000 to −5,000 is a new figure.
5. **The console.** Without the permission, the option editor shows a stored negative figure
   read-only with "You need: <label>"; a negative figure typed anew carries the same sentence under
   the field and Save stops before sending. Any `PERMISSION_DENIED` naming a permission reads
   "You need: <label>. Ask someone who holds it." in en, vi and ja.

## Consequences accepted

- With today's four fixed console roles, Owner and Admin already hold `console.catalog.manage`, so
  nobody's effective access changes until roles carry grants (ADR-0294 decisions 1–2); the permission
  is where HQ will then grant it apart. Owner-only by default would narrow Admin today instead.
- No protocol, event, migration or edge change; the store prices exactly as before. The console OpenAPI
  document describes the extra check in prose, as a permission that is not the route's own.
- The cloud and the console each work out "a negative figure not stored"; the cloud's answer is final.
