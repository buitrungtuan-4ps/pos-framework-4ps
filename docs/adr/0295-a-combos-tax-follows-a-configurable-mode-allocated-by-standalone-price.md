# ADR-0295 — A combo's tax follows a configurable mode, and its price is always allocated by standalone price

**Status** Proposed: waits on the owner (the resolution order of decision 3 and the open question in
decision 9) and on legal for the VN e-invoice rows (`countries/vn/CONFORMANCE.md` R25) · **Owner**
@maintainers-architecture · **Date** 2026-12-23 · Extends
[ADR-0291](0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md) decision 6 and
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md) · Relates to
[ADR-0292](0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md),
[ADR-0183](0183-a-country-pack-seeds-a-new-stores-settings.md),
[ADR-0223](0223-a-weighed-item-is-priced-by-its-weight.md) decision 3 (`forbidden_settings`),
[ADR-0219](0219-a-comp-and-a-price-override-each-need-a-reason-and-an-approver.md), [ADR-0028](0028-settlement-and-payment-invariant.md)

## Context

ADR-0291 decision 6 makes a combo an item of kind `COMBO` and fixes **one** tax rule: the combo price
is split across its components in proportion to their standalone prices, integer, remainder to the
dearest, and each part is taxed at its component's class. On 2026-12-23 the owner decided that this
rule is one of **two**, and that the choice is configuration:

- **By standalone price.** Combo A = Pizza A (standalone 100,000) + Coca (standalone 50,000). The sum
  is 150,000; the combo sells at 75,000 (−50 %), so Pizza's share is 50,000 and Coca's is 25,000, each
  taxed at its own rate. COGS and product mix use the same shares.
- **Per line item.** The combo is one line taxed at the combo item's own VAT rate.

Four things ADR-0291 leaves open also need an answer before combo code is written: what a component
with no standalone price weighs, how a line discount or comp is split, how a combo is reported, and
what voiding one component does. Nothing about combos has shipped yet (no `catalog_items.kind`, no
`tax_parts` reader), so no store's tax changes by this record.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep ADR-0291's one rule | No setting; already accepted | Not what the owner decided; a brand that files a combo at one rate cannot |
| B. **A `combo_tax_mode` setting (ADR-0160 scopes) plus an optional per-combo override; shares by standalone price recorded under both modes** | Both of the owner's modes; COGS and product mix never depend on the tax mode; a country restricts a mode with values, not code | One more setting, one catalog column, additive event fields |
| C. As B, without the per-combo override | Fewer places to look | A brand cannot mark one combo (e.g. a gift set filed as one product) differently from the rest |
| D. The mode only on each combo item | Visible where the combo is authored | Every combo must be set; no store or country default; against ADR-0160 |

**B is proposed.**

## Decision

1. **Setting.** `locale.combo_tax_mode` (beside `tax_rounding`), enum `COMBO_TAX_MODE_*`:
   `UNSPECIFIED` (read as the resolved default), `ALLOCATE_BY_STANDALONE_PRICE`, `COMBO_ITEM_RATE`.
   - **`ALLOCATE_BY_STANDALONE_PRICE`**: ADR-0291 decision 6, unchanged — extras *e*ᶜ come off the top,
     the rest *A* is split ⌊*A*·*w*ᶜ/Σ*w*⌋ in i128, the remainder (< number of components) to the
     largest *w*ᶜ, ties to the first in display order, then *e*ᶜ is added back. Parts sum exactly to the
     line total. Each part is taxed at its component's tax class rate on the order's channel. (Not
     `Money::allocate`, which gives the whole residual to the last weight; ADR-0291's rule is the
     accepted one.) Example with a remainder: combo at 100,001 over 100,000 and 50,000 gives 66,667 and
     33,333, remainder 1 to Pizza: **66,668 + 33,333**.
   - **`COMBO_ITEM_RATE`**: one taxable amount, the line total, at the combo item's own tax class.
2. **Default.** Framework default `ALLOCATE_BY_STANDALONE_PRICE` (ADR-0291's accepted rule). A
   country pack may seed a different value for new stores (`setting_defaults`, ADR-0183) and may refuse
   a mode (`forbidden_settings`, ADR-0223 decision 3): the cloud then refuses that value at every scope
   and on every combo item with `422` naming the field, and the compiler refuses to publish it. VN
   ships **no restriction** until legal answers R25; if legal requires allocation, the VN pack forbids
   `COMBO_ITEM_RATE` — a value in `countries/vn`, no branch in the core.
3. **Resolution, most decisive first:** (1) a mode the country forbids is never effective;
   (2) the combo item's own `catalog_items.combo_tax_mode`, when set; (3) store; (4) store group;
   (5) brand; (6) tenant; (7) the country pack's value; (8) the framework default. Steps 3–7 are
   ADR-0160's most-specific-wins. **For the owner:** this puts the per-combo override above the store,
   because it states how that product is filed; the alternative is store above item.
4. **Weights.** *w*ᶜ is the chosen component item's standalone price on the order's channel, from the
   price list in force (ADR-0292), × its quantity in the slot. The compiler resolves it per channel and
   ships it as an additive `allocation_weight` on each slot option of `MenuEntry.modifier_assignments`,
   so the edge never looks a price up offline. Where an item has no standalone price on that channel
   (not placed there, or `standalone = false`), the slot option may carry an authored
   `allocation_price` (minor units, > 0). With neither, **publish is refused `422`** naming the combo,
   the slot, the item and the channel. ADR-0291's equal-weights branch for Σ*w* = 0 becomes unreachable.
5. **Options and modifiers in a slot** are ADR-0291's extras: each option's price (`price_mode`; under
   a combo `UNSPECIFIED` reads as `FREE`) × quantity, with nested choices adding to their parent. An
   extra is never discounted by the combo; it joins its component's share and is taxed at that
   component's class, as a modifier on a standalone line is. Under `COMBO_ITEM_RATE` it is inside the
   one line.
6. **Discounts and comps.** A line discount or comp on a combo (ADR-0219) is split over the
   components' pre-discount shares by the same rule (remainder to the largest share, ties to display
   order); a comp zeroes every share. A bill-level discount reaches the combo line as today, then is
   split the same way. Under `COMBO_ITEM_RATE` the tax side sees one net amount; the shares are still
   split.
7. **Attribution under both modes.** `sales.order_line.added` gains, additively, `combo_tax_mode`
   (the mode applied, so a replay or report never re-reads configuration) and `component_shares`, one
   per chosen component: `menu_item_id`, `modifier_group_id`, `quantity`, `tax_class_id`,
   `extras_amount`, `allocated_amount` (share including extras; Σ = line total). `component_shares` is
   written whatever the mode, so COGS and a per-component sales report use the standalone-price
   allocation even when tax uses `COMBO_ITEM_RATE`. ADR-0291's `tax_parts` keeps its shape and means
   **what was taxed**: one entry per component under `ALLOCATE_BY_STANDALONE_PRICE`, one at the combo's
   class under `COMBO_ITEM_RATE`. The default product mix counts the combo as the product with its
   components as choices; a per-component report reads `component_shares` and needs no further event.
8. **VN e-invoice rows (R25, for legal).** Under `ALLOCATE_BY_STANDALONE_PRICE`: one goods row per tax
   part — the component's name, its allocated amount, its rate — grouped under the combo's name, the
   rows summing to the combo price. Under `COMBO_ITEM_RATE`: one row, the combo's name and price at the
   combo's rate. Today every VN class has one rate, so the tax amount is the same either way and only
   the rows differ. Legal confirms whether proportional allocation is an accepted method and which row
   layout is required; R25 stays *proposed* until then.
9. **Voiding one component — open for the owner.** (a) **Refuse** (recommended default): void the
   whole line and re-ring; no new rule, and a changed choice before the line is sent stays an edit of
   the line. (b) **Reprice**: drop the slot and recompute the combo without it; needs a rule for the
   new price (combo price minus that share, or a standalone total) and a reason code. Until the owner
   decides, (a) is what is built.

## Consequences accepted

- **Event and wire change, additive.** `combo_tax_mode` and `component_shares` on the line event,
  `allocation_weight` and `allocation_price` on the menu wire, `PROTOCOL_VERSION` unchanged; owner
  review of `pos-proto`; `events.txt` and `settings.txt` regenerated with `just snapshot`.
- **One additive migration**, the next free number after 0119: `catalog_items.combo_tax_mode`
  (nullable) and `catalog_modifier_group_options.allocation_price` (nullable); it may be the same
  migration that adds ADR-0291's `catalog_items.kind`.
- **Edge release gate.** A menu with a combo, or a non-default `combo_tax_mode`, is not published to a
  store whose release predates the edge that reads it (ADR-0291 decision 12): `409` naming the stores.
- **Money stays integer**; tax rounding stays per class or per rate as the country says (ADR-0028,
  ADR-0226). A console warning, not a refusal, shows when `COMBO_ITEM_RATE` taxes a combo whose
  components' rates differ from its own.
