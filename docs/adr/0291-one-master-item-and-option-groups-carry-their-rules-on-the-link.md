# ADR-0291 — One master item, and option groups carry their rules on the link

**Status** Accepted 2026-12-23 under the owner's approval (Phase 11, owner question 5.3) · **Owner** @maintainers-architecture ·
**Date** 2026-12-23 · Extends [ADR-0127](0127-modifier-groups-reach-the-edge.md),
[ADR-0066](0066-cloud-catalog.md) entities 4–5, [ADR-0144](0144-a-line-records-the-names-of-its-modifiers.md) ·
Relates to [ADR-0288](0288-a-display-category-may-have-a-parent.md), [ADR-0292](0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
**Amended by** [ADR-0301](0301-an-option-price-that-takes-money-off-needs-its-own-permission.md) — a negative option price needs `console.catalog.negative_option_price`

## Context

An item is already one master record (`catalog_items`), its price is already on the menu placement per
channel, and an option ("modifier") is already an item. What still forces copies is that everything
that varies sits on the item or on the group, never on the **link** between them:

- an option costs its item's own price, so "Large +50k on pizza A, +70k on B" needs two "Large" items;
- `min_select`/`max_select` belong to the group, so "required on A, optional on B" needs two groups;
- groups on an item come out in id order; there is no default choice, no quantity per option, no
  nesting ("Coke → no ice"), no preset note, no combo, no half-and-half;
- inbound orders (QR, marketplace, `/v1/orders`) price modifiers but never check the group rules.

`GAPS-AX.md` of Phase 11 has the audit.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| 1. Keep copying items and groups | No work | The owner's complaint stays; reports split one product across copies |
| 2. A variant entity (size × crust SKUs) | One SKU per variant | A second model beside groups; a matrix explodes with toppings; no combos |
| 3. **Rules on the link**: option row and assignment row carry price, default, quantity, order and overrides; the compiler resolves them | One item, one group, any rule per item; old fields still filled; every case below is data | Two tables, wire fields and a line-event field; an older edge would charge legacy prices → a publish gate |
| 4. As 3, but the compiler emits one synthetic group per distinct override set, so no new wire field for overrides | An older edge enforces min/max correctly | Ids nobody authored; prices still need new fields; harder to debug |
| 5. Combos as a campaign combo-price action | Matches spec §7 for "buy X+Y" promotions | No slots; the till must detect a set; kept for promotions only |
| 6. Half-and-half as its own `SPLIT_ITEM` line type | Spec §3 wording | A second mechanism for what is a required group with two choices |

Option 3 is chosen. Half-and-half and combos are the same mechanism (owner, 2026-12-23).

## Decision

1. **Master item.** `catalog_items` stays the one record of a product. Its price stays on the
   placement (and the derived price lists of ADR-0292). Nothing in this record copies an item.
2. **Option group** (`catalog_modifier_groups`) gains `pricing_mode`, `split`, `kitchen_only` and
   `name_translations`. Its options move to rows in a new `catalog_modifier_group_options`:
   `menu_item_id`, `price_mode`, `price_amount` (minor units), `price_bps`, `preselected`,
   `max_quantity` (1–99, default 1), `sort`. `member_item_ids` is still written, in option order.
3. **Option price mode**, enum `OPTION_PRICE_MODE_*`: `UNSPECIFIED` (read as `INHERIT`), `INHERIT` (the
   option item's price on the channel, today's rule), `FIXED` (`price_amount`), `ITEM_PLUS_AMOUNT`
   (item price + `price_amount`, which may be negative), `ITEM_PLUS_PERCENT` (item price +
   item price × `price_bps` / 10 000, rounded half-up to the currency's minor unit, then to the price
   list's `rounding_step` when one is set, ADR-0292), `FREE` (0). Integer minor units throughout. An
   option item that is not placed on the channel can still be offered with `FIXED` or `FREE`.
4. **Group assignment** (new `catalog_modifier_group_assignments`, item ↔ group): `min_select`,
   `max_select` (nullable: absent = the group's), `sort`, and optional per-option overrides of
   `price_mode`/`price_amount`/`price_bps`/`preselected`. `attached_item_ids` is still written.
   Under an item of kind `COMBO`, an `UNSPECIFIED` option price reads as `FREE`.
5. **Nesting.** An option's item may have its own assignments. Depth is at most `MAX_OPTION_DEPTH` =
   3 (item → option → option's option). A write that would cycle or go deeper is refused `422`
   naming the field; the compiler skips such a branch (ADR-0288's posture).
6. **Combo.** `catalog_items.kind` (`ITEM_KIND_UNSPECIFIED` = standard, `ITEM_KIND_COMBO`). A combo's
   assignments are its slots and its placement price is the combo price. Tax: each component keeps its
   own tax class. For a combo line of whole quantity *q* with total *T*, let *e*ᶜ be each top-level
   component's charged extras (its option price and its nested choices) × *q*, *A* = *T* − Σ*e*ᶜ, and
   *w*ᶜ the component item's standalone price on the channel. Each component gets
   ⌊*A*·*w*ᶜ/Σ*w*⌋ (i128, equal weights if Σ*w* = 0); the remainder (< number of components) goes to
   the largest *w*ᶜ, ties to the first in display order; then *e*ᶜ is added. Parts sum to *T* exactly
   and the bill taxes each part at its class. A combo with no component chosen is taxed at its own
   class. Under today's VN table every class has one rate, so no VN amount changes; whether a combo is
   one e-invoice row or one per component goes to legal (`countries/vn/CONFORMANCE.md` R25).
7. **Half-and-half / portions** are an item with a required group, `min_select = max_select = N`.
   The group's `pricing_mode`, enum `GROUP_PRICING_MODE_*`: `UNSPECIFIED` (read as `SUM`), `SUM`,
   `MAX`, `AVERAGE_ROUND_UP` (ceiling of the mean, in minor units). `split = true` makes each chosen
   option consume 1/N of its recipe and print as "½ Margherita".
8. **Notes.** A preset note is an option in a group with `FREE` prices and `kitchen_only = true`
   (printed on the ticket, not on the guest receipt unless a country requires it). Its choices are
   catalog ids: no PII, and reportable. The free-text note stays as ADR-0157 has it.
9. **Order.** Assignments by `sort` then group id; options by `sort` then item id. The compiler emits
   them sorted; nothing in a client sorts.
10. **Wire, additive, `PROTOCOL_VERSION` unchanged.** `MenuModifierGroup` gains `options` (each
    `menu_item_id`, `price`, `preselected`, `max_quantity`, the price already resolved per channel),
    `pricing_mode`, `split`, `kitchen_only`; `MenuEntry` gains `kind`, `standalone` (default true;
    false for an item offered only as an option) and `modifier_assignments` (resolved `min_select`,
    `max_select`, option overrides). Old fields are still filled. `sales.order_line.added` gains
    `modifier_choices` (`menu_item_id`, `modifier_group_id`, `quantity`, `parent_index`,
    `unit_price`, `display_name`) and, for a combo, `tax_parts` (`tax_class_id`, `tax_rate`,
    `line_total`); `modifier_menu_item_ids` still lists each choice once per unit of quantity.
11. **Pricing and validation are one function in `pos-core`** (rule of ADR-0292): base price + each
    group's mode over its choices' prices × quantity, nested choices adding to their parent; a unit
    price below zero is refused. The same function checks the rules — counts are sums of quantities,
    an option over its `max_quantity`, outside its group or past the depth is refused — on **every**
    line path, inbound included. An inbound line that leaves a required group empty gets its
    preselected options, then is checked.
12. **Publish gate.** A menu that uses any field above is not published to a store whose reported
    release predates the edge that reads it; the publish answers `409` naming the stores, the rule
    package pins already follow (ADR-0189). A menu that uses none compiles byte-identical to today.
13. **Versioning.** The published catalog is versioned whole (ADR-0066); items and groups are not
    versioned one by one; every authoring write is audited as today.

## Consequences accepted

- `pos-proto` and the line event change (owner review). Both are additive with round-trip tests.
- Two migrations, both additive; the legacy columns are still written until a later deprecation.
- Negative `ITEM_PLUS_AMOUNT` needs no new permission: it is authoring under the existing catalog
  permission, and a line can never go below zero. Owner may ask for a permission instead.
- Stores on an older release keep their last menu until they update (the gate).
