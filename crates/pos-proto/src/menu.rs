// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store's authoritative menu catalog ([ADR-0063](../../../docs/adr/0063-store-menu-catalog.md)).
//!
//! # Why the store needs a price book at all
//!
//! The dine-in path prices on the *device*: a waiter's tablet holds the menu it synced, so the edge
//! records the amounts the device captured and never reprices ([ADR-0026](../../../docs/adr/0026-port-shapes.md),
//! `docs/pos-spec.md` §14.2). An **inbound** order — a marketplace order, `POST /v1/orders`, a QR
//! guest — has no device in the loop: it arrives as `(menu_item_id, quantity)` and nothing else. So
//! the store server itself must be able to turn that into a priced line, or the `OrderIn` contract's
//! rule 2 ("the store's price wins") and rule 3 ("an unknown item is refused, never substituted")
//! have nothing to stand on. This catalog is that price book.
//!
//! # Why the type is here and not in `pos-core`
//!
//! Same two reasons the [`crate::locale::TaxRateTable`] is here. `pos-core` reprices from the catalog
//! and must not depend on anything downstream of `pos-proto`
//! ([ADR-0013](../../../docs/adr/0013-async-strategy.md)); and the catalog crosses the wire — the
//! cloud publishes it to stores inside the configuration tree
//! ([ADR-0033](../../../docs/adr/0033-config-tree.md)), so it needs the same forward-compatible
//! serialisation as every other configuration shape. The *logic* that consumes it — repricing — is
//! domain, and lives in `pos_core::menu`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::campaign::PublishedSchedule;
use crate::enums::SalesChannel;
use crate::ids::{CourseId, MenuItemId, ModifierGroupId, TaxClassId};
use crate::item_codes::ItemCodes;
use crate::locale::{ComboComponentVoid, ComboTaxMode};
use crate::money::Money;
use crate::text::DisplayName;
use crate::ulid::Ulid;
use crate::wire_enum;
use crate::wire_enum::{Open, is_absent};

wire_enum! {
    /// What an item is ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 6). `Unspecified` is a standard item, which every item was before.
    ItemKind, prefix = "ITEM_KIND";
    /// A combo: its groups are its slots, its price is the combo price, and its line's price is
    /// split over the chosen components by standalone price
    /// ([ADR-0295](../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
    Combo = "COMBO",
}

wire_enum! {
    /// How an option in a group is priced
    /// ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 3). `Unspecified` reads as [`Inherit`](Self::Inherit), or as [`Free`](Self::Free)
    /// under a combo.
    OptionPriceMode, prefix = "OPTION_PRICE_MODE";
    /// The option's master item's price on the channel.
    Inherit = "INHERIT",
    /// Its own amount.
    Fixed = "FIXED",
    /// The master item's price plus an amount, which may be negative.
    ItemPlusAmount = "ITEM_PLUS_AMOUNT",
    /// The master item's price plus a share of it, in basis points.
    ItemPlusPercent = "ITEM_PLUS_PERCENT",
    /// Nothing.
    Free = "FREE",
}

wire_enum! {
    /// How a channel's price is derived from its base channel's
    /// ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
    /// decision 1). `Unspecified` reads as [`None`](Self::None).
    PriceAdjustMode, prefix = "PRICE_ADJUST_MODE";
    /// The base price itself.
    None = "NONE",
    /// The base price plus an amount, which may be negative.
    PlusAmount = "PLUS_AMOUNT",
    /// The base price plus a share of it, in basis points.
    PlusPercent = "PLUS_PERCENT",
}

wire_enum! {
    /// How a group's choices add up to the line's price (ADR-0291 decision 7). `Unspecified` reads
    /// as [`Sum`](Self::Sum).
    GroupPricingMode, prefix = "GROUP_PRICING_MODE";
    /// Every choice's price, added.
    Sum = "SUM",
    /// The dearest choice's price: a half-and-half pizza at its dearer half.
    Max = "MAX",
    /// The mean of the choices' prices, rounded up to the minor unit.
    AverageRoundUp = "AVERAGE_ROUND_UP",
}

/// One sellable item in the store's catalog: what it is called, what it costs, and how it is taxed.
///
/// The fields are exactly those a `sales.order_line.added` event captures for a line, because that is
/// what repricing produces — the catalog is the source the store reads to fill them for an inbound
/// order the way a device fills them for a dine-in one.
///
/// A modifier is itself a `MenuEntry`: choosing "extra cheese" adds that entry's `unit_price` to the
/// line, so a modifier that the store does not sell is refused exactly as an unknown base item is
/// ("modifiers are optional additions priced when chosen", `pos-core` inventory §8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuEntry {
    /// The item this prices — the identifier an inbound order names.
    pub menu_item_id: MenuItemId,
    /// The name to show the guest, captured onto the line so it never re-reads the live menu. Always
    /// present, and the fallback for a locale [`display_name_translations`](Self::display_name_translations)
    /// does not carry.
    pub display_name: DisplayName,
    /// The name in each locale the item is translated into, keyed by locale code (`"vi"`, `"en"`, …)
    /// ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md), Track M4). The store's display
    /// language selects one at the edge with [`localized_name`](Self::localized_name); a locale absent
    /// here falls back to [`display_name`](Self::display_name), so an item with no translations behaves
    /// exactly as it did before. Additive and `#[serde(default)]`: an older edge that predates the
    /// field ignores it, and a book that omits it still loads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub display_name_translations: BTreeMap<String, DisplayName>,
    /// The store's price per unit. Integer [`Money`]; the caller's quote never overrides it.
    pub unit_price: Money,
    /// The tax class, which the channel-keyed [`crate::locale::TaxRateTable`] turns into a rate.
    pub tax_class_id: TaxClassId,
    /// The modifier groups a guest must be asked about for this item, by id
    /// ([ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md)).
    ///
    /// The inverted half of the cloud's `attached_item_ids`: the till asks *what must I ask about
    /// this item?* once per tap, and the answer is here rather than at the end of a scan over every
    /// group in the book. The groups themselves live once on [`MenuCatalog`], so this is ids and
    /// not copies.
    ///
    /// Additive and `#[serde(default)]`: an item with no modifiers carries an empty list and
    /// behaves exactly as it did before the field existed.
    #[serde(default)]
    pub modifier_group_ids: Vec<ModifierGroupId>,
    /// The course this item goes out on, or `None` for an item on no course
    /// ([ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
    ///
    /// **The item declares it, not the line.** A pizza is a main; making a server say so on every tap
    /// would be a tap per dish for a fact the catalog already knows. The compiled form of the
    /// authoring column the cloud carries, so a till can group an order into starters, mains and
    /// desserts without a second read.
    ///
    /// An id, not a name and not a position: the course itself lives once on [`MenuCatalog`], for the
    /// reason [`modifier_group_ids`](Self::modifier_group_ids) is ids too. Resolve it with
    /// [`MenuCatalog::course_for`].
    ///
    /// `None` is every item in every store that has authored no course, which is what the field
    /// defaults to. Additive and `#[serde(default)]`: an edge that predates it ignores it, and a book
    /// that omits it loads unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<CourseId>,
    /// Whether the item can be sold right now: one 86'd (out of stock, or paused) is refused rather
    /// than promised. Absent in the document means available, as an item on the menu is.
    #[serde(default = "available_by_default")]
    pub available: bool,
    /// Its `barcodes`, `plu` and `open_price`; absent when it has none (ADR-0222).
    #[serde(default, skip_serializing_if = "ItemCodes::is_empty")]
    pub codes: ItemCodes,
    /// Whether the item may be sold as a line of its own. `false` for an item the catalog carries
    /// only because a group offers it as an option at its own price, with no price of its own on
    /// this channel ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10). Absent means `true`, as every entry was before.
    #[serde(default = "available_by_default", skip_serializing_if = "is_true")]
    pub standalone: bool,
    /// This item's own rules for the groups it attaches, where they differ from the group's, in
    /// the order [`modifier_group_ids`](Self::modifier_group_ids) names them (ADR-0291 decision 4).
    /// Empty for an item whose groups all apply as authored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifier_assignments: Vec<MenuModifierAssignment>,
    /// The weekly windows the item is sold in, in the store's local time
    /// ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
    /// decision 3): a weekday mask (Monday = bit 0) and a half-open span of local minutes, which
    /// may wrap past midnight. Empty means always; outside every window the edge refuses a line as
    /// it refuses an 86'd item. Left out of the document while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub availability: Vec<PublishedSchedule>,
    /// Whether the item is a combo (ADR-0291 decision 6). Left out of the document for a standard
    /// item.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub kind: Open<ItemKind>,
    /// This combo's own tax mode, above the store's `locale.combo_tax_mode` (ADR-0295 decision
    /// 3). Absent (`UNSPECIFIED`) for no override and on every item that is not a combo.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_tax_mode: Open<ComboTaxMode>,
    /// This combo's own rule for voiding one component, above the store's
    /// `locale.combo_component_void` (ADR-0295 decision 9). Absent for no override.
    #[serde(default, skip_serializing_if = "is_absent")]
    pub combo_component_void: Open<ComboComponentVoid>,
}

/// Whether a flag holds its default `true`, so it is left out of the document.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field by reference"
)]
const fn is_true(value: &bool) -> bool {
    *value
}

/// Whether a flag holds its default `false`.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field by reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// One option of a group as a store reads it: the item and what this link sets, its price already
/// resolved for the channel ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
/// decision 10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuOption {
    /// The item offered.
    pub menu_item_id: MenuItemId,
    /// What choosing one adds, before the group's pricing mode.
    pub price: Money,
    /// Chosen before anyone taps.
    #[serde(default, skip_serializing_if = "is_false")]
    pub preselected: bool,
    /// How many of it one line may take. Absent means one.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub max_quantity: u16,
}

/// The default [`MenuOption::max_quantity`].
const fn one() -> u16 {
    1
}

/// Whether a quantity holds its default of one.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if hands the field by reference"
)]
const fn is_one(value: &u16) -> bool {
    *value == 1
}

/// One item's own rule for a group it attaches (ADR-0291 decision 4): the counts it requires, and
/// the options whose price or preselection differ on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuModifierAssignment {
    /// The group.
    pub modifier_group_id: ModifierGroupId,
    /// The fewest choices on this item.
    pub min_select: u16,
    /// The most choices on this item.
    pub max_select: u16,
    /// Options as they stand on this item, replacing the group's option of the same item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub option_overrides: Vec<MenuOption>,
    /// On a combo's slot, what one of each option weighs when the combo's price is split
    /// (ADR-0295 decision 4): its item's standalone price on this channel, or its authored
    /// `allocation_price`. The edge multiplies it by the quantity chosen. Empty on any other item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allocation_weights: Vec<MenuAllocationWeight>,
}

/// What one option of a combo's slot weighs when the combo's price is split (ADR-0295 decision 4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuAllocationWeight {
    /// The option's item.
    pub menu_item_id: MenuItemId,
    /// One of it, in the channel's currency; above zero.
    pub allocation_weight: Money,
}

/// The default for [`MenuEntry::available`] when a document omits it: an item on the menu is for sale.
const fn available_by_default() -> bool {
    true
}

impl MenuEntry {
    /// A sellable catalog entry.
    #[must_use]
    pub fn new(
        menu_item_id: MenuItemId,
        display_name: DisplayName,
        unit_price: Money,
        tax_class_id: TaxClassId,
    ) -> Self {
        Self {
            menu_item_id,
            display_name,
            display_name_translations: BTreeMap::new(),
            unit_price,
            tax_class_id,
            modifier_group_ids: Vec::new(),
            course_id: None,
            available: true,
            codes: ItemCodes::default(),
            standalone: true,
            modifier_assignments: Vec::new(),
            availability: Vec::new(),
            kind: Open::default(),
            combo_tax_mode: Open::default(),
            combo_component_void: Open::default(),
        }
    }

    /// The same entry, attaching these modifier groups.
    #[must_use]
    pub fn with_modifier_groups(mut self, group_ids: Vec<ModifierGroupId>) -> Self {
        self.modifier_group_ids = group_ids;
        self
    }

    /// The same entry on a course (ADR-0130).
    #[must_use]
    pub const fn with_course(mut self, course_id: CourseId) -> Self {
        self.course_id = Some(course_id);
        self
    }

    /// The same entry marked 86'd — present in the catalog but not for sale right now.
    #[must_use]
    pub fn out_of_stock(mut self) -> Self {
        self.available = false;
        self
    }

    /// The same entry with its per-locale names set (ADR-0074). [`display_name`](Self::display_name)
    /// stays the fallback; each translation overrides it for its locale at the edge.
    #[must_use]
    pub fn with_name_translations(mut self, translations: BTreeMap<String, DisplayName>) -> Self {
        self.display_name_translations = translations;
        self
    }

    /// The name to show in `language`: the translation for that locale if the entry carries one, else
    /// [`display_name`](Self::display_name). Total and never-blank — an untranslated item shows its
    /// default name rather than nothing.
    #[must_use]
    pub fn localized_name(&self, language: &str) -> &DisplayName {
        self.display_name_translations
            .get(language)
            .unwrap_or(&self.display_name)
    }
}

/// A course as the compiled book carries it: a named point in the service sequence
/// ([ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
///
/// On the catalog rather than repeated inside each entry, exactly as [`MenuModifierGroup`] is and for
/// the same reason: one "Main" pinned to forty dishes would be forty copies of the same name and
/// position, and forty chances for them to disagree after a partial sync. The entry names its course
/// by id ([`MenuEntry::course_id`]), so nothing ever scans.
///
/// The compiled view of the cloud's `Course`, and deliberately smaller: no `tenant_id`, no `etag`, no
/// `status`. An archived course is simply not published — the same relationship [`MenuModifierGroup`]
/// has to the group it compiles from, applied to a second entity rather than invented again.
///
/// **The `sort` is the point.** "Starter before main before dessert" is the entire meaning of the
/// grouping; a set of names with no order is a taxonomy, not a service sequence. The cloud emits
/// these already sorted, ties broken by id, so a reader may take the order as given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuCourse {
    /// The course's identifier, which a [`MenuEntry`] names.
    pub course_id: CourseId,
    /// The name to show ("Starter", "Main"), and the fallback for a locale the map below omits.
    pub display_name: DisplayName,
    /// The name in each locale the course is translated into, exactly as a [`MenuEntry`] and a
    /// [`MenuModifierGroup`] carry theirs ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md)).
    #[serde(default)]
    pub display_name_translations: BTreeMap<String, DisplayName>,
    /// Where it falls in the service sequence, ascending.
    ///
    /// Carried as well as pre-sorted, because a screen that filters the list — a station showing only
    /// the courses it cooks — still needs to know the gaps, and rebuilding an order from position in
    /// a filtered list is how "main" ends up before "starter" on one screen and not another.
    pub sort: i32,
}

impl MenuCourse {
    /// A course at a position in the sequence.
    #[must_use]
    pub fn new(course_id: CourseId, display_name: DisplayName, sort: i32) -> Self {
        Self {
            course_id,
            display_name,
            display_name_translations: BTreeMap::new(),
            sort,
        }
    }

    /// The same course with its per-locale names set (ADR-0074).
    #[must_use]
    pub fn with_name_translations(mut self, translations: BTreeMap<String, DisplayName>) -> Self {
        self.display_name_translations = translations;
        self
    }

    /// The course's name in `locale`, falling back to [`display_name`](Self::display_name).
    #[must_use]
    pub fn localized_name(&self, locale: &str) -> &DisplayName {
        self.display_name_translations
            .get(locale)
            .unwrap_or(&self.display_name)
    }
}

/// The store's price book: the items it sells and what they cost.
///
/// A modifier group as a **store** reads it: the rule, the choices, and the names
/// ([ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md)).
///
/// The compiled view of the cloud's `ModifierGroup` (ADR-0066 entity 5), and deliberately smaller
/// than it: no `tenant_id`, no `etag`, no `status`. An archived group is simply not published, the
/// way an unavailable item is published-and-flagged rather than reasoned about at the till. This is
/// the `CatalogItem` → [`MenuEntry`] relationship applied to a second entity, not a new kind of sync.
///
/// **Attachment is inverted on the way down.** The cloud holds `attached_item_ids` on the group,
/// because one "Size" group pinned to forty pizzas is how a person authors it. A till asks the
/// opposite question, once per tap — *what must I ask about this item?* — so the compiled entry
/// carries [`MenuEntry::modifier_group_ids`] and nothing ever scans every group looking for itself.
///
/// **Required is `min_select >= 1`.** There is no second flag: one number cannot disagree with
/// itself, and a `required` boolean beside a minimum is the kind of pair that drifts and then has to
/// be reconciled in a refund.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuModifierGroup {
    /// The group's identifier, which a [`MenuEntry`] names.
    pub modifier_group_id: ModifierGroupId,
    /// The name to show ("Size", "Extra toppings"), and the fallback for a locale the map below
    /// does not carry.
    pub display_name: DisplayName,
    /// The name in each locale the group is translated into, exactly as [`MenuEntry`] carries its
    /// own ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md)).
    #[serde(default)]
    pub display_name_translations: BTreeMap<String, DisplayName>,
    /// How many choices a guest must make. **Zero means optional**; one or more means required.
    pub min_select: u16,
    /// How many choices a guest may make at most.
    pub max_select: u16,
    /// The items offered as choices. Each is an ordinary menu item with its own price and its own
    /// recipe (ADR-0066 entity 4), which is why a fired line consumes the base recipe plus one per
    /// modifier (`docs/pos-spec.md` §8) rather than needing a second kind of thing.
    pub member_menu_item_ids: Vec<MenuItemId>,
    /// The options with their resolved prices, in display order (ADR-0291 decision 10). Empty for a
    /// group authored before options, whose members are priced as their own items.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<MenuOption>,
    /// How the choices add up; absent reads as `SUM` (ADR-0291 decision 7).
    #[serde(default, skip_serializing_if = "is_absent")]
    pub pricing_mode: Open<GroupPricingMode>,
    /// Each choice is 1/N of one item: half-and-half.
    #[serde(default, skip_serializing_if = "is_false")]
    pub split: bool,
    /// Preset notes: printed for the kitchen, not the guest (ADR-0291 decision 8).
    #[serde(default, skip_serializing_if = "is_false")]
    pub kitchen_only: bool,
}

impl MenuModifierGroup {
    /// A group with a rule and members and none of ADR-0291's link data.
    #[must_use]
    pub fn new(
        modifier_group_id: ModifierGroupId,
        display_name: DisplayName,
        (min_select, max_select): (u16, u16),
        member_menu_item_ids: Vec<MenuItemId>,
    ) -> Self {
        Self {
            modifier_group_id,
            display_name,
            display_name_translations: BTreeMap::new(),
            min_select,
            max_select,
            member_menu_item_ids,
            options: Vec::new(),
            pricing_mode: Open::from_known(GroupPricingMode::Unspecified),
            split: false,
            kitchen_only: false,
        }
    }

    /// Whether a guest must choose from this group — `min_select >= 1`, and nothing else.
    #[must_use]
    pub const fn required(&self) -> bool {
        self.min_select >= 1
    }

    /// The group's name in `locale`, falling back to [`display_name`](Self::display_name).
    #[must_use]
    pub fn localized_name(&self, locale: &str) -> &DisplayName {
        self.display_name_translations
            .get(locale)
            .unwrap_or(&self.display_name)
    }
}

/// A list of rows rather than a map, for the same reason [`crate::locale::TaxRateTable`] is — it
/// survives JSON round-tripping through the configuration tree, and it is a shape a person can read
/// in a diff ([ADR-0010](../../../docs/adr/0010-naming-standard.md)). Lookups are a linear scan; a
/// store's menu is a couple of hundred items and an order a handful of lines, so the scan is never
/// the cost that matters, and a `Vec` keeps the wire form honest.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuCatalog {
    items: Vec<MenuEntry>,
    /// The modifier groups any of these items attach, by id.
    ///
    /// On the catalog rather than repeated inside each entry: one "Size" group pinned to forty
    /// pizzas would otherwise be forty copies of the same rule, and forty chances for them to
    /// disagree after a partial sync. Additive and `#[serde(default)]`, so a book that omits it
    /// loads unchanged and an edge that predates the field ignores it.
    #[serde(default)]
    modifier_groups: Vec<MenuModifierGroup>,
    /// The courses any of these items go out on, in service order (ADR-0130).
    ///
    /// Beside the modifier groups and for the same reasons: once on the catalog rather than repeated
    /// per entry, and additive with `#[serde(default)]`, so a book that omits it loads unchanged and
    /// an edge that predates the field ignores it. Already sorted by the compiler, ties broken by id.
    #[serde(default)]
    courses: Vec<MenuCourse>,
}

impl MenuCatalog {
    /// An empty catalog — a store with no menu published yet, which sells nothing to an inbound
    /// channel until one is (a safe default: it never guesses a price).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            modifier_groups: Vec::new(),
            courses: Vec::new(),
        }
    }

    /// A catalog from its rows, carrying no modifier groups and no courses.
    ///
    /// The items are the catalog's reason to exist, so this is the constructor a test reaches for; a
    /// catalog that also carries groups or courses is built by adding them. Deliberately **not** used
    /// to rebuild an existing catalog — see [`localized`](Self::localized), which has to carry every
    /// other field across and once did not.
    #[must_use]
    pub const fn from_items(items: Vec<MenuEntry>) -> Self {
        Self {
            items,
            modifier_groups: Vec::new(),
            courses: Vec::new(),
        }
    }

    /// Adds an entry, for building a catalog in code or a test.
    #[must_use]
    pub fn with(mut self, entry: MenuEntry) -> Self {
        self.items.push(entry);
        self
    }

    /// Adds a modifier group, for building a catalog in code or a test.
    #[must_use]
    pub fn with_modifier_group(mut self, group: MenuModifierGroup) -> Self {
        self.modifier_groups.push(group);
        self
    }

    /// Every modifier group this catalog carries.
    #[must_use]
    pub fn modifier_groups(&self) -> &[MenuModifierGroup] {
        &self.modifier_groups
    }

    /// The groups attached to `menu_item_id`, in the order the entry names them.
    ///
    /// A group an entry names but the catalog does not carry is skipped rather than refused: a
    /// partial publish is a real state, and a till that dropped the whole item because one rule
    /// arrived late would stop selling a pizza over a missing "extra cheese".
    #[must_use]
    pub fn groups_for(&self, menu_item_id: MenuItemId) -> Vec<&MenuModifierGroup> {
        let Some(entry) = self
            .items
            .iter()
            .find(|entry| entry.menu_item_id == menu_item_id)
        else {
            return Vec::new();
        };
        entry
            .modifier_group_ids
            .iter()
            .filter_map(|id| {
                self.modifier_groups
                    .iter()
                    .find(|group| group.modifier_group_id == *id)
            })
            .collect()
    }

    /// Adds a course, for building a catalog in code or a test.
    #[must_use]
    pub fn with_course(mut self, course: MenuCourse) -> Self {
        self.courses.push(course);
        self
    }

    /// Every course this catalog carries, **in service order** — the cloud emits them sorted, ties
    /// broken by id, so a caller may take the order as given rather than sorting it again.
    #[must_use]
    pub fn courses(&self) -> &[MenuCourse] {
        &self.courses
    }

    /// The course an item goes out on, or `None` for an item on no course.
    ///
    /// A course an entry names but the catalog does not carry answers `None` rather than refusing —
    /// the posture [`groups_for`](Self::groups_for) already takes, and for the same reason: a partial
    /// publish is a real state, and a till that dropped a pizza because its course arrived late would
    /// stop selling over a word on a ticket.
    #[must_use]
    pub fn course_for(&self, menu_item_id: MenuItemId) -> Option<&MenuCourse> {
        let course_id = self.get(menu_item_id)?.course_id?;
        self.courses
            .iter()
            .find(|course| course.course_id == course_id)
    }

    /// Every entry.
    #[must_use]
    pub fn items(&self) -> &[MenuEntry] {
        &self.items
    }

    /// The entry for an item, or `None` if the store does not carry it.
    #[must_use]
    pub fn get(&self, menu_item_id: MenuItemId) -> Option<&MenuEntry> {
        self.items
            .iter()
            .find(|entry| entry.menu_item_id == menu_item_id)
    }

    /// Whether the catalog carries anything at all — false for a store whose menu is not yet
    /// published.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// How many items the catalog carries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// The same catalog with every name resolved to `language` (ADR-0074) — the store's display
    /// language applied once, at the edge, so the priced line, the receipt and the till's own
    /// prompts read in the store's language. A name with no translation for `language` keeps its
    /// default (never-blank). The lookup by id is unchanged, so repricing a base item or a modifier
    /// reads the localized name uniformly.
    ///
    /// **Everything the catalog carries comes across.** This was written as `from_items(…)`, which
    /// silently dropped the modifier groups
    /// ([ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md)): a store that
    /// published a display language got a menu with no groups on it at all, so an item the guest
    /// must be asked about was sold without asking. Resolving a name is not a reason to lose a rule,
    /// and the shape is now "the same catalog, with the names resolved" rather than "a new catalog
    /// from these items" — which is what let a second field go missing without a word.
    #[must_use]
    pub fn localized(&self, language: &str) -> Self {
        Self {
            items: self
                .items
                .iter()
                .map(|entry| {
                    let mut localized = entry.clone();
                    localized.display_name = entry.localized_name(language).clone();
                    localized
                })
                .collect(),
            modifier_groups: self
                .modifier_groups
                .iter()
                .map(|group| {
                    let mut localized = group.clone();
                    localized.display_name = group.localized_name(language).clone();
                    localized
                })
                .collect(),
            courses: self
                .courses
                .iter()
                .map(|course| {
                    let mut localized = course.clone();
                    localized.display_name = course.localized_name(language).clone();
                    localized
                })
                .collect(),
        }
    }
}

/// One channel's price book within a [`MenuBook`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct ChannelCatalog {
    /// The channel this catalog prices. `Open`, so a book published by a newer cloud that has learned
    /// a channel this build has not still deserialises — the same rule [`crate::locale::TaxRateRow`]
    /// follows for the rate table.
    pub sales_channel: Open<SalesChannel>,
    /// The price book in force on that channel.
    pub catalog: MenuCatalog,
}

/// The store's price book, resolved per sales channel.
///
/// [ADR-0063](../../../docs/adr/0063-store-menu-catalog.md) gave the store one flat [`MenuCatalog`];
/// [ADR-0066](../../../docs/adr/0066-cloud-catalog.md) makes the compiled `menu` node a `MenuBook`, so
/// the same item can be one price dine-in and another on delivery **without reshaping** the tested
/// [`MenuEntry`] / reprice contract. The cloud resolves the channel at compile time and emits one
/// catalog per channel; the edge selects the catalog for an inbound order's channel with
/// [`MenuBook::catalog_for`] and reprices from it exactly as before.
///
/// A list of rows plus a `fallback`, for the same round-trips-in-a-diff reason [`MenuCatalog`] and
/// [`crate::locale::TaxRateTable`] are lists. A single-channel store is the degenerate case: one row,
/// or just the fallback.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct MenuBook {
    channels: Vec<ChannelCatalog>,
    /// The catalog used for a channel that has no row of its own. Empty by default — a store with no
    /// fallback simply sells nothing on an unconfigured channel, the same safe default an empty
    /// [`MenuCatalog`] already is. `#[serde(default)]` so a book that omits it still loads.
    #[serde(default)]
    fallback: MenuCatalog,
    /// The menu the book was compiled from, the head of its inheritance chain
    /// ([ADR-0267](../../../docs/adr/0267-a-stores-menu-node-names-the-menu-it-was-compiled-from.md)).
    ///
    /// The cloud sets it so its console can tell which menu a store runs; the edge reads it and
    /// decides nothing with it. Absent from a book compiled before it existed, and omitted then, so
    /// an older book loads and round-trips unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, nullable = false))]
    menu_id: Option<Ulid>,
    /// Each price list's catalog
    /// ([ADR-0300](../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
    /// decision 3), at most [`MAX_PRICE_LISTS`]. Omitted while empty, so a book with none
    /// round-trips byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    price_lists: Vec<PriceListCatalog>,
}

impl MenuBook {
    /// An empty book — no channel priced and no fallback, so it sells nothing anywhere until the
    /// cloud publishes one. The safe default, like [`MenuCatalog::new`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: Vec::new(),
            fallback: MenuCatalog::new(),
            menu_id: None,
            price_lists: Vec::new(),
        }
    }

    /// A book from its channel rows, with an empty fallback.
    #[must_use]
    pub const fn from_channels(channels: Vec<ChannelCatalog>) -> Self {
        Self {
            channels,
            fallback: MenuCatalog::new(),
            menu_id: None,
            price_lists: Vec::new(),
        }
    }

    /// Adds (or, in code, appends) a channel's catalog.
    #[must_use]
    pub fn with(mut self, sales_channel: SalesChannel, catalog: MenuCatalog) -> Self {
        self.channels.push(ChannelCatalog {
            sales_channel: Open::from_known(sales_channel),
            catalog,
        });
        self
    }

    /// Sets the fallback catalog used for channels without a row of their own.
    #[must_use]
    pub fn with_fallback(mut self, fallback: MenuCatalog) -> Self {
        self.fallback = fallback;
        self
    }

    /// Names the menu the book was compiled from (ADR-0267).
    #[must_use]
    pub const fn with_menu_id(mut self, menu_id: Ulid) -> Self {
        self.menu_id = Some(menu_id);
        self
    }

    /// The menu the book was compiled from, when the book names one (ADR-0267).
    #[must_use]
    pub const fn menu_id(&self) -> Option<Ulid> {
        self.menu_id
    }

    /// Every channel row.
    #[must_use]
    pub fn channels(&self) -> &[ChannelCatalog] {
        &self.channels
    }

    /// The fallback catalog.
    #[must_use]
    pub const fn fallback(&self) -> &MenuCatalog {
        &self.fallback
    }

    /// The catalog to price a channel from: the channel's own row if the book carries one, otherwise
    /// the fallback. Total — it always returns a catalog (empty if nothing is configured), so the
    /// caller reprices uniformly and an unpriced channel refuses every line as `UnknownItem` rather
    /// than needing a separate "no catalog" branch. An unrecognised channel row never answers for a
    /// known channel, the same guard [`crate::locale::TaxRateTable::rate_for`] applies.
    #[must_use]
    pub fn catalog_for(&self, sales_channel: SalesChannel) -> &MenuCatalog {
        self.channels
            .iter()
            .find(|row| {
                row.sales_channel.known() == sales_channel && !row.sales_channel.is_unrecognised()
            })
            .map_or(&self.fallback, |row| &row.catalog)
    }

    /// Adds a price list's catalog under `sales_channel` (ADR-0300 decision 3).
    #[must_use]
    pub fn with_price_list(
        mut self,
        sales_channel: SalesChannel,
        price_list_code: PriceListCode,
        catalog: MenuCatalog,
    ) -> Self {
        self.price_lists.push(PriceListCatalog {
            sales_channel: Open::from_known(sales_channel),
            price_list_code,
            catalog,
        });
        self
    }

    /// Every price list's catalog.
    #[must_use]
    pub fn price_lists(&self) -> &[PriceListCatalog] {
        &self.price_lists
    }

    /// The price list catalog for `price_list_code` under `sales_channel`, if the book carries one.
    #[must_use]
    pub fn price_list(
        &self,
        sales_channel: SalesChannel,
        price_list_code: &PriceListCode,
    ) -> Option<&MenuCatalog> {
        self.price_lists
            .iter()
            .find(|row| {
                !row.sales_channel.is_unrecognised()
                    && row.sales_channel.known() == sales_channel
                    && row.price_list_code == *price_list_code
            })
            .map(|row| &row.catalog)
    }

    /// The catalog an order on `sales_channel` from a vendor that names `price_list_code` is
    /// priced from (ADR-0300 decision 4): the list's catalog when the book carries it, otherwise
    /// the channel's, as [`catalog_for`](Self::catalog_for) answers.
    #[must_use]
    pub fn catalog_for_price_list(
        &self,
        sales_channel: SalesChannel,
        price_list_code: Option<&PriceListCode>,
    ) -> &MenuCatalog {
        price_list_code
            .and_then(|code| self.price_list(sales_channel, code))
            .unwrap_or_else(|| self.catalog_for(sales_channel))
    }

    /// Whether the book prices nothing at all — no channel row and an empty fallback.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty() && self.fallback.is_empty()
    }
}

mod choice;
pub use choice::ModifierChoice;
mod combo;
pub use combo::{ComboComponentShare, LineTaxPart};
mod price_list;
pub(crate) use price_list::lenient_price_list_code;
pub use price_list::{MAX_PRICE_LIST_CODE_LEN, MAX_PRICE_LISTS, PriceListCatalog, PriceListCode};

#[cfg(test)]
mod tests;
