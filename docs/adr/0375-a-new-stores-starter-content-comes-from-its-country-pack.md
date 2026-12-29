# ADR-0375 — A new store's starter content comes from its country pack

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0269](0269-the-console-shows-a-countrys-content-from-its-pack.md) decision 3 and
[ADR-0105](0105-a-country-pack-is-values.md) · Relates to
[ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md) and
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)

## Context

The new-store wizard can fill an empty chain with a starter: tax classes and rates, reason codes and kitchen
stations. The one starter there is, Vietnam's, is written in the console's code, with the 8 % and 10 % rates,
names in Vietnamese only and a station called "Bếp pizza". ADR-0269 accepted it there as data offered for one
country. A second country's starter would be a console change, and a changed tax rate is edited in two places,
the pack and the console, whose 8 % the pack does not state at all.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep starters in the console, one for each country | Every country edits the console, which a pack exists to prevent |
| B | **The country module states its starter, and the console applies what the cloud serves** | The module trait and an admin answer grow |
| C | The cloud writes the starter itself when it creates a store | HQ no longer chooses, and the pending-changes review is passed by |

**B.** It is how ADR-0269 already moved the timezone and the tax caption.

## Decision

1. **`CountryModule` gains `starter()`**, empty by default: tax classes, each with its name and its rate; reason
   codes, each with its code, names and acts; and station names. Values only, like the rest of a pack.
2. **Every name is a text per language**, with English required, so a chain reads its starter in its own language.
   Names are generic to a restaurant: no dish, no brand. The starter is written in the language of the person
   applying it, or English where the pack has none.
3. **A rate is stated once, in the module.** A starter's tax class takes its rate from the same constants as the
   pack's rate table. A starter states standing rates only. A rate the law grants for a time, as Vietnam's 8 %,
   is not in a starter, which would keep offering it after the law ends it, until a release: HQ adds that class
   in the review, where the wizard says so for a country that has one. A test over every compiled-in
   pack holds each starter's classes to a stated rate and its reason codes to acts that exist.
4. **`GET /admin/countries` answers it**, and the console offers a starter wherever a country's is not empty. The
   console's own preset is deleted.
5. **How it is applied does not change**: only what is not there yet is added, by name or code; it is authoring,
   and HQ reviews it before anything reaches a store.

## Configuration

None. What a starter wrote is ordinary authoring, which HQ edits.

## Consequences accepted

- Vietnam keeps its starter with the standing rate, and "Kitchen" in place of the pizza station. Japan and India get one when someone
  who knows the trade there writes it.
- Every rate and class name is **to be confirmed by the accountant** of the country, as the pack's rates are.
- A chain that was already set up from a starter is not touched.
