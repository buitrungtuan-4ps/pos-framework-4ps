# ADR-0298 — A receipt's modifier rows and an e-invoice's combo rows are settings until legal answers

**Status** Accepted 2026-12-23 under the owner's decision ("configurable whichever way legal
rules") · **Owner** @maintainers-architecture · **Date** 2026-12-23 · Amends
[ADR-0207](0207-a-receipt-is-a-structured-template-per-store-and-channel.md) decision 3 and
[ADR-0295](0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md) decision 8
· Relates to [ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0223](0223-a-weighed-item-is-priced-by-its-weight.md) decision 3 (`forbidden_settings`),
[ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md)

## Context

Two Vietnamese rules wait on legal (`countries/vn/CONFORMANCE.md`):

- **R14.** A receipt template may not leave out the item rows' modifiers. Today the VN, JP and IN
  packs list `MODIFIERS` in `receipt_required_sections`, and the cloud refuses such a template
  `SECTION_REQUIRED` (ADR-0207 decision 3).
- **R25.** How a combo appears on the e-invoice. Today `pos_country_vn::einvoice::combo_goods_rows`
  gives one goods row while every taxed part shares a rate, and one row per rate otherwise
  (ADR-0295 decision 8).

On 2026-12-23 the owner decided that both become configuration, so a store can run either answer
now and the legal answer becomes a data change in the country pack, not a code change.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Wait for legal, keep the code | Nothing to build | A brand that wants the other reading cannot have it; a legal answer is a code change and a release |
| B. **Two ADR-0160 settings, today's behaviour the default; the pack forbids a value once legal rules** | Either reading now; no store changes until someone sets a value; the answer is one `forbidden_settings` entry | Two settings; a forbidden value must stop being effective, not only stop being written |
| C. A per-country switch in code | No console surface | A branch per answer; against [ADR-0105](0105-a-country-pack-is-values.md) |

For R25, a third value `ONE_ROW` (one row always) was considered and dropped: one goods row cannot
carry two rates, so where the parts' rates differ it would have to split exactly as the default
does, and where they match it is the default.

**B is chosen** (owner, 2026-12-23).

## Decision

1. **`receipt.modifier_rows`** on the `receipt` node, enum `RECEIPT_MODIFIER_ROWS_*`:
   `UNSPECIFIED` (read as the default), `REQUIRED` (the default) and `OPTIONAL`.
   - `REQUIRED`: the item rows' modifiers are required wherever the store's country pack lists
     `MODIFIERS` in `receipt_required_sections`. That is today's behaviour; in a country whose pack
     lists nothing, a template may leave them out under either value.
   - `OPTIONAL`: a template may leave them out even where the pack lists them.
   - The cloud refuses a `receipt.templates` write that turns `modifiers` off (`SECTION_REQUIRED`,
     as today) unless `receipt.modifier_rows` resolves to `OPTIONAL` at every store the write
     reaches and at the written scope itself. The edge's receipt renderer prints the modifier rows,
     whatever the template says, while its country requires them and the store's value is not
     `OPTIONAL`; so setting `REQUIRED` again takes effect at once, without editing templates.
   - **One rule, one list.** The setting does not add a second check. It edits the country's
     required-sections list for a store: under `OPTIONAL`, `MODIFIERS` is taken out of that store's
     list. Every check that reads the list reads the edited one: the template write above, the
     renderer, and any later check on guest paper such as the print bindings of ADR-0297.
2. **`einvoice.combo_rows`** on the `einvoice` node, enum `EINVOICE_COMBO_ROWS_*`:
   `UNSPECIFIED` (read as the default), `ONE_ROW_WHEN_RATES_MATCH` (the default) and
   `ROW_PER_COMPONENT`.
   - `ONE_ROW_WHEN_RATES_MATCH`: ADR-0295 decision 8 unchanged. One row per combo at its price while
     every taxed part has one rate; one row per rate otherwise.
   - `ROW_PER_COMPONENT`: one row per taxed part, each the combo's name with the component's, its
     allocated amount and its rate, summing to the combo's price. A combo taxed whole
     (`COMBO_TAX_MODE_COMBO_ITEM_RATE`) has one part, so it is one row under either value.
3. **Scopes and resolution.** Both are ADR-0160 settings at tenant, brand, store group and store,
   the most specific winning. No country seeds a value (`preset: None`), so **no store changes
   behaviour until someone sets a value**.
4. **The pack decides once legal rules, with values only.** A pack may forbid a value in
   `forbidden_settings` (ADR-0223 decision 3): the cloud then refuses it at every scope with
   `SETTING_FORBIDDEN_BY_COUNTRY`, and **a value the pack forbids is never effective**, so a store that
   already holds it runs the other value:
   - R14 required: VN forbids `RECEIPT_MODIFIER_ROWS_OPTIONAL`; the renderer prints modifiers. R14
     not required: VN drops `MODIFIERS` from `receipt_required_sections`, and both values print as
     the template says.
   - R25 one row per component required: VN forbids `EINVOICE_COMBO_ROWS_ONE_ROW_WHEN_RATES_MATCH`
     and may seed `ROW_PER_COMPONENT` for new stores (ADR-0183). One row required: VN forbids
     `EINVOICE_COMBO_ROWS_ROW_PER_COMPONENT`.

## Consequences accepted

- **Additive.** Two fields on published nodes and two wire enums in `pos-proto`;
  `PROTOCOL_VERSION` unchanged; `settings.txt` regenerated; console strings in en, ja and vi.
- `CONFORMANCE.md` R14 and R25 read "configurable; default X; the pack forbids Y once legal
  confirms" and stay unconfirmed until then.
- A template write that reaches no store is checked at its own scope: setting `OPTIONAL` at a
  narrower scope than the template does not let it through.
- The legal answer still needs a release of the pack, but no code change and no migration.
