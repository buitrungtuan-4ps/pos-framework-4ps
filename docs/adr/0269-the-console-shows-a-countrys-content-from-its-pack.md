# ADR-0269 — The console shows a country's own content from its pack

**Status** Accepted 2026-12-09 under the owner's approval of UX Phase 4 · **Owner** @maintainers-architecture ·
**Date** 2026-12-09 · UX Phase 4 ("Sẵn sàng đa quốc gia") · Extends
[ADR-0105](0105-a-country-pack-is-values.md) · Relates to [ADR-0074](0074-localization-and-tax.md),
[ADR-0225](0225-a-vietnamese-store-issues-its-e-invoice-and-the-cloud-submits-it.md),
[ADR-0240](0240-the-cloud-allocates-each-issuing-points-invoice-symbol.md),
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)

## Context

The partner review (ux-global findings 2, 3, 7 and 9) found Vietnamese content shown to every
country. The new-store wizard asks for the name first and offers the "Pizza 4P's VN" preset (VAT
8 % and 10 %) whatever country is chosen. The e-invoice screen tells a Japanese store it cannot
take money without a symbol like 1C26MAA. The console fills the tax-registration caption (MST,
登録番号, GSTIN) and the timezone from tables written in its own code, because the compiled pack
does not carry them (UX Phase 1 left a pack-carried timezone for an ADR, REPORT §13).

The owner's rule is that configuration is never hardcoded. A country's facts belong in its pack
(ADR-0105), and the console should read them, not test for `VN`.

## Options considered

1. **Keep tables in the console and add `if country === "VN"` where content differs.** Cheapest,
   but every new country edits the console, which is what a country pack exists to prevent.
2. **Add the facts to `LocalePack` in `pos-proto`.** The edge does not need them, and it would
   change a wire type for console copy.
3. **Add them to the `CountryModule` trait and answer them on `GET /admin/countries`** (chosen).
   The trait is where a country already states its symbol rule and its required receipt sections,
   and the console already reads that route.

## Decision

1. **Two values join `CountryModule`**, each with a default of `None`, so a pack that says nothing
   changes nothing:
   - `tax_registration_label()`: what the country's paper calls the seller's tax registration
     ("MST", "登録番号", "GSTIN");
   - `civil_timezone()`: the IANA timezone a store keeps its business date in, for a country with
     one civil time. A country with several returns `None` and the operator chooses.
2. **`GET /admin/countries` answers three more fields per country**, all additive:
   `tax_registration_label` and `timezone` (absent when the pack has none) and `einvoice_symbols`,
   true when the pack allocates e-invoice symbols (`allocate_invoice_symbol` answers for index 1).
3. **The console reads them and drops its own tables.**
   - **The wizard asks the country first.** Once one is chosen it shows what that country's pack
     sets up: currency, whether prices include tax, the tax-registration caption, the timezone,
     the receipt sections the law requires, and the e-invoice symbol only where the pack has one.
   - **A template names its country.** The "Pizza 4P's VN" preset is data with `country: "VN"`
     and is offered only for that country. A copy of another store is offered for any country.
   - **The e-invoice screen follows the store's country.** Its symbol content shows only where
     the store's pack allocates symbols. Elsewhere it says that this country's pack has no
     e-invoice symbol, and nothing more.
   - **Store settings fills the caption and timezone from the pack**, as it already fills the
     currency.
4. **Nothing at a store changes.** The facts are console help; the edge reads none of them, and
   no published node gains a field.

## Consequences accepted

- The `CountryModule` trait gains two provided methods; the VN, JP and IN packs override them, and
  the reference country (ZZ) does not. No `pos-proto`, event, migration or edge route change.
- `GET /admin/countries` gains three response fields; the console's API types are regenerated.
- A country added later gets correct wizard content by writing its pack, with no console change.
