# ADR-0303 — A role's discount ceiling is set per currency

**Status** Accepted 2026-12-24 under the owner's decision ("mỗi loại tiền một trần riêng"); a
permissions change, approved by a human before merge (AGENTS.md §6) · **Owner**
@maintainers-architecture · **Date** 2026-12-24 · Amends
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md) (decision 3's "the highest
ceiling") and the column comment of migration `0065` ("no currency column") · Relates to
[ADR-0134](0134-a-currency-says-how-many-decimals-it-has.md),
[ADR-0296](0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)

## Context

A role belongs to the tenant, and its discount ceiling is one integer, `discount_ceiling_minor`.
Every store reads it in its own currency, so a ceiling of 100,000 is 100,000 ₫ at a store in Vietnam
and ₹1,000.00 at a store in India. The console now shows the figure as money in the top-bar store's
currency, which makes the mismatch visible but does not fix it. A chain in several countries cannot
give its *Cashier* a ceiling that is right everywhere. The owner decided (2026-12-24) that a role
carries **one ceiling per currency**, and that, as for prices, configuration stays flexible: a store
with no figure of its own uses the older one.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. One figure per role, converted between currencies by a rate | One number to type | Needs exchange rates, which the system does not have; the ceiling moves with the rate |
| B. A ceiling per store or per store group | Fine-grained | A role is tenant policy; forty stores mean forty figures for one *Cashier*; not what was decided |
| C. **A list of ceilings by currency on the role, resolved when a store's roster is compiled; the old figure is the fallback** | Exact in each currency; no protocol or edge change; existing data keeps working | The console must ask which currencies to fill |
| D. Send every currency's figure to the edge and let it choose | The edge decides alone | Changes `pos-proto` and the edge for a choice the cloud can already make |

Option **C**.

## Decision

1. **Storage.** A role gains `discount_ceilings`: a list of `{ "currency_code", "amount_minor" }`
   (the money shape of `naming-and-api.md` §3.2), at most one entry per ISO 4217 currency, each
   amount a non-negative integer in that currency's minor unit, sorted by currency code. It is a
   `jsonb` column on `role_templates`, `[]` by default, so it shares the role's version (ADR-0094).
   At most 32 entries.
2. **The old figure stays, as the fallback.** `discount_ceiling_minor` is kept, read and written as
   before, and is deprecated: it now means "the ceiling in any currency the list does not name". No
   value is converted or copied between the two, and the migration writes nothing into the list.
   An existing role behaves exactly as today until somebody adds an entry.
3. **Resolution, per store, in the cloud.** The people compiler already compiles one `permissions`
   node per store. For each role a person holds there, it takes the list's entry for the store's
   currency (the `currency_code` of the store's published `locale` node, read as its country already
   is); if there is none, or the store's currency is not known, `discount_ceiling_minor`; if that is
   also absent, no ceiling. The person's ceiling is then the highest of their roles' resolved ceilings,
   as ADR-0158 decision 3 says, with "no ceiling" below every figure.
4. **The edge does not change.** The node's per-person `discount_ceiling_minor` keeps its meaning:
   already in the store's currency. An absent one is still read as **zero**, so every discount needs
   `billing.discount.override_ceiling` and a manager's PIN. No `pos-proto` field, protocol version
   or event changes.
5. **API, additive.** `GET /admin/roles` returns `discount_ceilings` on every role (always present,
   `[]` when none). `POST /admin/roles` takes it (absent is `[]`). `PATCH /admin/roles/{role_id}`
   takes it, and **absent keeps the stored list**, so a client that predates the field does not wipe
   it. A code that is not three upper-case letters, a negative amount, a repeated currency or more
   than 32 entries is refused `400` naming `discount_ceilings`. The audit entries `role.create` and
   `role.update` record the list beside the old figure.
6. **Reaching the stores.** A role edit reaches a store when its people are published, exactly as a
   changed ceiling does today. A store whose currency changes needs its people published again, as
   one whose country changes does (ADR-0296); that gap is not new and is not closed here.
7. **The console.** The role editor shows one row per currency: each currency the role already names,
   the top-bar store's currency, and any currency the operator adds from the countries this build
   carries (`GET /admin/countries`). Each is typed and shown as money in its own currency's decimals
   (ADR-0134). An empty row is no entry. The old figure, when set, is shown as "Any other currency" in
   minor units and can be cleared but not newly set. The role table shows each role's ceilings per
   currency.

## Consequences accepted

- A ceiling is now exact in every currency a tenant fills in; a currency it does not fill in reads
  the old figure, which can still be wrong for it, and the console says so beside that figure.
- The cloud decides which figure a store gets, so a store sees only its own. A wrong or missing store
  currency falls back to the old figure rather than failing the publish.
- How a permission limit is evaluated changes, so each pull request implementing this needs a human
  reviewer's approval before merge.
- The console asks the operator to pick currencies rather than listing those of the tenant's stores,
  which would cost a configuration read per store; a later change may add a cloud read of the
  currencies in use.
