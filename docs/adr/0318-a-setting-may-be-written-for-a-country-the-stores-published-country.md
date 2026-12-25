# ADR-0318 — A setting may be written for a country, and reaches the stores whose published locale names it

**Status** Accepted 2026-12-25 under the owner's round-3 rule ("multi-country, flexible, nothing
hardcoded"); the order in decision 2 is the recommendation, open to the owner before the code merges
· **Owner** @maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md) decision 3 (a
fifth scope) · Extends [ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md) · Relates to
[ADR-0105](0105-a-country-pack-is-values.md), [ADR-0189](0189-a-store-runs-a-package-version-hq-pins.md),
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md),
[ADR-0296](0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md),
[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)

## Context

A setting is written at the tenant, a brand, a store group or one store (ADR-0160 decision 3). No
scope means "this tenant's stores in Vietnam". Three round-3 records ran into this:

- **[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)** built a country scope only for event retention, in its own table.
- **[ADR-0314](0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)** told a chain that wants one discount-rounding rule per country to make one store
  group per country.
- Round-3 findings on rounding and ceilings found the same gap.

A store group per country is manual. A new store that nobody adds to the group runs the tenant's
value. Many settings differ by country: receipt languages, tax and discount rounding, e-invoice
behaviour, and every threshold counted in money, because a store's currency follows its country.
Country packs (ADR-0183) seed such values, but only onto a new store, one store at a time.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep one store group per country | Manual; a new store is forgotten; the group means two things |
| B | A country scope per feature (ADR-0308's shape) | Every feature rebuilds it; the console has as many pickers as features |
| C | **A fifth scope, `COUNTRY`, in the register, for every store-wide setting** | One resolution-order change in the cloud |

**C.**

## Decision

1. **`SETTING_SCOPE_COUNTRY`.** An additive value of `SettingScope`. Its `scope_id` is an ISO 3166-1
   alpha-2 code in capitals (`VN`). Like every other value, a country value belongs to one tenant: it
   means "this tenant's stores in that country". Facts that hold for every tenant in a country stay in
   the country's pack (ADR-0105), reviewed in `countries/<cc>/`.
2. **Order: store, then store group, then country, then brand, then tenant.** The most specific scope
   wins, as before:

   | Order | Why it was not chosen |
   |---|---|
   | tenant < country < brand < group < store | A single-brand chain, Pizza 4P's today, writes at its brand, and that would override every country value |
   | **tenant < brand < country < group < store** | Chosen. A brand value says "everywhere this brand trades". A country value says "here, by law or by market". When both set the same setting, the local one should win. A brand that needs its own value in one country uses a store group, which already sits above country |
   | A tenant field that chooses between the two (as ADR-0296) | Two resolution paths for every setting, and the console preview must follow both, for a case a store group already covers. Not built (YAGNI, `docs/design-principles.md`) |
   | A "brand in a country" scope | A sixth scope for a case a store group covers |

   Brand and country are both ranks of their own, so a store can never be reached twice at one rank.
   The only rank two values can share is still the store group, with the existing tie rule.
3. **A store's country is its published one.** That is the `country_code` of the store's effective
   `locale` node, as people grants (ADR-0294, ADR-0296 decision 6), retention (ADR-0308) and new-store
   values (ADR-0183) already read it. It is not the hosting region (ADR-0114), and there is no second
   copy in the registry that could drift. A store that has published no locale is reached by no
   country value, only by its tenant, brand, groups and itself. The cloud reads every store's country
   for a request in one read of the stores' current layers (`ConfigTreeStore::published_countries`),
   never their history.
4. **When the country changes, the store moves in the same request.** A locale publish that
   changes or first sets a store's country republishes the store's settings, resolved with its new
   country, before it answers, through the same seam that gives a new store its values
   (ADR-0266). The old country's values stop reaching the store and the new one's start with no
   hand step: the locale's version, then the settings' version, a moment apart. If that republish
   fails, the locale stays published and the next settings publish to the store carries the new
   values. Values written at the store itself are kept: a move is not a reset.
5. **Every store-wide setting may be written at a country.** `COUNTRY` is added to the register's
   store-wide scopes. A setting about the tenant's people (tenant only) or one a store decides alone
   (store only) does not gain it. `locale.country_code` is not a setting and never becomes one, because
   it decides which country value applies. The register, `docs/configuration.md` and
   `docs/snapshots/settings.txt` gain the scope line through their generator. No line is removed.
6. **Writing and refusing.** `PUT /admin/settings` and `DELETE /admin/settings` take
   `SETTING_SCOPE_COUNTRY` with the code. A malformed code is refused with `scope_id`
   `INVALID_FORMAT`. A well-formed code that no store has yet is accepted and reaches no store, so a
   chain can prepare a country before it opens there. The answer lists the stores reached, as at any
   scope. The checks every write already runs apply unchanged to the stores the country reaches:
   validation, confirmation, country law (ADR-0223, ADR-0229), the package lock (ADR-0189, which now
   counts country among the broader scopes) and dropped tokens (ADR-0260).
7. **No new permission.** A write at a country needs the permission the setting declares
   (ADR-0294 decision 3), as at any other scope. Console admins' permissions are still
   deployment-wide (ADR-0296 decision 5). When console grants become scoped, a country grant will
   map onto this scope. That slice changes permissions and goes to a human reviewer. This record's
   code does not.
8. **A country pack seeds a country, on request.** `POST /admin/settings/country-defaults` takes a
   tenant and a country. It writes, at that country scope, each value the country's pack gives
   (`setting_defaults`, ADR-0183) that the tenant has not set at that country. Each value is marked
   with the pack's country, as store-scope seeds are, and the call can be previewed first
   (`dry_run`). It is an explicit, audited act, never an automatic one: a value written at a country
   changes the stores already open there. The new-store values (ADR-0183 decision 3) stay as they
   are, and skip a setting that the store's country scope already sets for the tenant, so the store
   inherits it rather than holding a copy.
9. **The console authors it like the other scopes.** The Settings scope picker gains **Country**.
   Its target list holds the countries of the tenant's stores and of the compiled-in packs. A value
   that reaches a store from a country says so ("from Vietnam"). History and the wording screen name
   the scope. The country-defaults action sits on the Country scope, with its preview.

### ADR-0308

[ADR-0308](0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)'s "tenant in a country" row is this scope, for a policy no store runs. It keeps its own
table for two reasons. Its values combine as a legal floor (the longest wins), not by "the most
specific wins". And its cell and country rows hold for every tenant of a cell, which a tenant's
register cannot express. It should converge on this record in two ways. First, it should read a
store's country through the same `published_countries` read, so there is one answer to "which country
is this store in". Second, its authoring route, when it lands, should use the same scope picker.
If a second floor-combined policy appears, the register can gain a floor combination and ADR-0308's
tenant rows can move into it. That is a third occurrence, and it is not built now.

## Consequences accepted

- A settings request reads the tenant's stores' countries once: one query over the current layers.
  A tenant with no country value pays the read but resolves exactly as before. A property test
  holds a register with no country values to the resolution before this record.
- `pos-proto` gains one enum value (a protocol-minor, additive change) and every store-wide setting
  gains one scope line in the snapshots. The edge is unchanged: it receives resolved values, so an
  edge on any release runs a country value.
- A store with no published locale gets no country value. A chain that relies on country values
  publishes each store's locale first. The console's store checklist already asks for it.
- A country value applies to every brand of the tenant in that country. A brand that differs there
  uses a store group, which wins over the country.
- A value a country's law forbids is refused at the write when a store the country reaches is
  already there. For a country no store is in yet, the store's edge refuses the act once one opens,
  as it does today for a store whose country is not known yet (ADR-0223 decision 3).
