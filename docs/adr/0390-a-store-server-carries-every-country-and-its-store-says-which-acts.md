# ADR-0390 — A store server carries every country, and the country published for its store says which one acts

**Status** Accepted 2026-12-31 (design review, delegated by the owner) · **Owner** @maintainers-architecture ·
**Date** 2026-12-31 · Replaces the selection rule of [ADR-0027](0027-country-modules.md) for `pos_edge` ·
Relates to [ADR-0114](0114-region-is-required-recorded-visible.md),
[ADR-0223](0223-a-weighed-item-is-priced-by-its-weight.md),
[ADR-0226](0226-a-japanese-receipt-is-a-qualified-invoice.md),
[ADR-0229](0229-the-e-invoice-issue-moment-is-a-schedule.md),
[ADR-0298](0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)

## Context

A country's law reaches a store in two ways. The cloud, which carries every country, publishes its defaults as
settings. The store server applies the rest itself, from the country module compiled into it: whether a buyer's
tax code is well formed, how tax rounds, the latest an e-invoice may be issued, a weight that may not be typed,
modifier rows a receipt must show.

ADR-0027 made the module a Cargo feature a fork enables, and left the default empty because "a default country
would silently pick a tax regime". The release builds `cargo build -p pos-edge` with no feature, so **no released
store server carries any country**. Its log says so, `country modules loaded countries=[]`, and none of the rules
above is applied anywhere: a Japanese store rounds tax by class instead of once per rate, and a Vietnamese one
accepts any tax code. Nothing refuses and nothing alerts, because an empty registry is a valid one.

The registry also answers for the build, not for a store. With two countries compiled in it applies the strictest
of both, so adding the features to the release alone would hold a Vietnamese store to Japan's rounding.

## Options considered

| | For | Against |
|---|---|---|
| A. One build per country | A store holds only its own law; nothing to choose at run time | A release becomes three targets times each country, each signed, hosted and rolled out; the console must hand each store the right file, and an update that sends the wrong one changes its tax silently; a new country needs a workflow change |
| B. The release names the features | No default in the manifest | Needs a workflow change, and every other build of the edge (the container image, a fork, a developer's) forgets it again |
| **C. Every supported country by default, chosen by the store's published country** | One file for every store and every country; adding a country changes no workflow; the cloud already works this way | Each store carries code for countries it is not in (measured below) |

**C.** ADR-0027 refused it for the size of a store PC. Measured on x86-64 Linux with the release's own profile, the
store server is 22,565,368 bytes with no country and 22,579,064 with three: 14 KB more, or 0.06 %. A module is tables
and checks, not data.

## Decision

1. **`pos-edge` enables `country-vn`, `country-jp` and `country-in` by default.** `country-zz`, the reference
   module, stays out. A fork that wants fewer builds with `--no-default-features` and names its own.
2. **The store's published country chooses the module, and nothing else does.** It is `locale.country_code`, which
   a store must have to sell in the console's checklist (ADR-0114). It is read again on every configuration the
   store applies, and on the restart that restores the last one, so a change takes effect without a restart.
3. **No module acts for a store that has none, and nothing stands in for it.** The store server never falls back to
   the only country in the build, to the last one, or to the first.
   - **No country published**: a store with no country published opens no bill, and the till says why. It is a store
     not yet set up, and a bill opened then would carry terms nobody chose.
   - **A country this build does not carry**: it sells, the till shows the warning on every screen, and its
     heartbeat raises an alert at HQ. The cloud does not publish a country to a store whose release lacks it
     ([ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md) decision 5), so this is a
     store whose release went back.
4. **Every rule asks the store's module.** The registry's answers for the whole build (`forbids`,
   `tax_rounding_scope`, `einvoice_issue_limit`, and iterating `modules()` to validate a tax code) are removed, so
   no caller can take the union of several countries. What was set once at start is set again when the country
   changes, in both directions: leaving Japan lifts Japan's rules.
5. **A bill keeps the terms it was opened under**
   ([ADR-0355](0355-a-bill-keeps-the-terms-it-opened-with.md)). A country published while a bill is open changes
   the next bill.
6. **`cargo xtask countries` holds the default to the tree**: a country under `countries/`, but for `zz`, that
   `pos-edge` does not enable by default fails the check. A new country cannot be left out of the release again.

## What does not change

No event, port, setting or protocol. No `.github/` file: the release's own line builds the right binary. The cloud
already carries every country and picks by the store.

## Consequences accepted

- Released store servers begin to apply rules they skipped. A Vietnamese till refuses a malformed tax code, and the
  latest moment its country allows for issuing an invoice binds its schedule. No Vietnamese amount moves. A Japanese
  bill's tax can differ by a few yen from what the previous release charged, by design. Nothing runs in production.
- The tests that build every feature exercised several countries at once, and many had none. Each names one now, as
  the demo store and the till's own suites do.
- Which rules a country states, and their values, stay as each module has them and as its `CONFORMANCE.md` marks
  for confirmation. This record adds no legal fact.

## How it is proved

`cargo build -p pos-edge` as the release runs it reports `VN`, `JP` and `IN`. A store published as Vietnam refuses
a malformed tax code that the same binary, published as Japan, does not judge by Vietnam's rule; its tax rounds by
class, and Japan's once per rate; republishing the country moves both. One fixed Vietnamese bill has the same figures
to the đồng before and after. A store with no country opens no bill and says so.
