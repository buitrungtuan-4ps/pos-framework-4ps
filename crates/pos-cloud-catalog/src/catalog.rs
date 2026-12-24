// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud catalog authoring seam ([ADR-0066](../../../docs/adr/0066-cloud-catalog.md)).
//!
//! The rich, normalized *source of truth* an operator edits — items, menus that inherit, and the
//! per-channel prices an item carries in a menu. It is deliberately distinct from two things it feeds:
//! the [`config_tree`](crate::config_tree), which carries only the *compiled* output a store pulls,
//! and the [`registry`](crate::registry), which is identity and naming. The compiler
//! (a later slice) resolves this model per `(store × channel)` into the flat
//! [`pos_proto::MenuBook`] the edge reprices from; nothing here crosses the wire to a store.
//!
//! This slice lands the item master, menus (with inheritance), and menu placements — the inputs a
//! `MenuBook` is compiled from. Modifier groups, the display taxonomy and layouts are later slices of
//! the same seam. Prices are a **T2** asset (a pricing model): authored and compiled in the cloud,
//! never written to a log or an event.
//!
//! The seam is a trait so it runs against an in-memory fake in tests and a `store-postgres` table in
//! the cloud, exactly as [`RegistryStore`](crate::registry::RegistryStore) does — the same
//! create/list/update shape, tenant-scoped and RLS-isolated, entities archived rather than
//! hard-deleted so a compiled menu that referenced one still resolves.

use core::fmt;
use core::future::Future;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use pos_proto::campaign::PublishedSchedule;
use pos_proto::display::GridPosition;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{
    CourseId, DisplayCategoryId, DisplaySubcategoryId, MenuItemId, TaxClassId, TenantId,
};
use pos_proto::item_codes::ItemCodes;
use pos_proto::menu::{GroupPricingMode, PriceListCode};
use pos_proto::money::Money;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use crate::media::MediaId;
use crate::paging::{Page, PageRequest};
use crate::registry::EntityStatus;
use crate::version::{CreateOutcome, UpdateOutcome, Version, Versioned};

/// A menu's identifier — a ULID minted at creation. A menu is an authoring concept: the compiled
/// [`pos_proto::MenuBook`] carries its id only as a plain ULID naming where it came from (ADR-0267),
/// so its id is defined here beside the seam rather than in [`pos_proto::ids`], the same way a
/// `BrandId` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
#[schema(value_type = String)]
pub struct MenuId(Ulid);

impl MenuId {
    /// Wraps a ULID as a menu id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }

    /// The underlying ULID.
    #[must_use]
    pub const fn as_ulid(self) -> Ulid {
        self.0
    }
}

impl fmt::Display for MenuId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An item category's identifier — a ULID minted at creation. The operational taxonomy is a
/// cloud-authoring concept (reporting/tax-default/kitchen grouping); like [`MenuId`], its id is
/// defined beside the seam rather than in [`pos_proto::ids`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
#[schema(value_type = String)]
pub struct ItemCategoryId(Ulid);

impl ItemCategoryId {
    /// Wraps a ULID as an item-category id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }

    /// The underlying ULID.
    #[must_use]
    pub const fn as_ulid(self) -> Ulid {
        self.0
    }
}

impl fmt::Display for ItemCategoryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An item sub-category's identifier — a ULID minted at creation, nested under an [`ItemCategoryId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
#[schema(value_type = String)]
pub struct ItemSubcategoryId(Ulid);

impl ItemSubcategoryId {
    /// Wraps a ULID as an item-sub-category id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }

    /// The underlying ULID.
    #[must_use]
    pub const fn as_ulid(self) -> Ulid {
        self.0
    }
}

impl fmt::Display for ItemSubcategoryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// An item category — the operational taxonomy for reporting, tax defaults and kitchen grouping
/// (ADR-0066 entity 2). This is **not** the presentation taxonomy a screen groups by (that is a
/// [display category](DisplayCategory-like) delivered in the layout, entity 11); a product-mix report
/// groups by *this*.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ItemCategory {
    /// The category id.
    pub item_category_id: ItemCategoryId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name (`Pizza`, `Beverage`, `Dessert`).
    pub name: String,
    /// Active or archived.
    pub status: EntityStatus,
}

/// An item sub-category — a refinement of an [`ItemCategory`] (ADR-0066 entity 3).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ItemSubcategory {
    /// The sub-category id.
    pub item_subcategory_id: ItemSubcategoryId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The parent category this refines.
    pub item_category_id: ItemCategoryId,
    /// The human name (`Thin crust`, `Soft drink`).
    pub name: String,
    /// Active or archived.
    pub status: EntityStatus,
}

/// A tax class — a named bucket an item belongs to, whose rate the store's channel-keyed
/// [`pos_proto::locale::TaxRateTable`] resolves at reprice time (ADR-0066 entity 10; D6).
///
/// The class itself is country-agnostic (`alcohol`, `standard`, `takeaway-reduced`); the *rate* for
/// each `(tax_class, channel)` lives in the store's locale pack, not here. This entity exists so the
/// operator picks a tax class **by name** when authoring an item, instead of pasting a
/// [`TaxClassId`] ULID — the same "kill the ULID" move [ADR-0065](../../../docs/adr/0065-cloud-org-registry.md)
/// made for tenants and stores. Its id is the [`TaxClassId`] an item's `tax_class_id` references.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TaxClass {
    /// The tax-class id — the [`TaxClassId`] an item references and the rate table is keyed by.
    pub tax_class_id: TaxClassId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name (`Standard 10%`, `Alcohol`, `Takeaway reduced`).
    pub name: String,
    /// Active or archived.
    pub status: EntityStatus,
}

/// An item in the catalog — the product master.
///
/// Its id is a [`MenuItemId`], the same identifier the compiled [`pos_proto::MenuEntry`] names and an
/// inbound order references: the item authored here is the item priced downstream. This slice carries
/// the fields a `MenuEntry` needs (name, tax class); its operational category, recipe/BOM link and
/// the rest arrive with later slices.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CatalogItem {
    /// The item's id — shared with the compiled menu entry and any inbound order that names it.
    pub menu_item_id: MenuItemId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name (the default caption, before a layout overrides it per channel). Always
    /// present, and the fallback for a locale [`name_translations`](Self::name_translations) omits.
    pub name: String,
    /// The item's name in each locale it is translated into, keyed by locale code (`"vi"`, `"en"`, …)
    /// ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md), Track M4). The compiler carries
    /// these onto the [`pos_proto::MenuEntry`]; the store's display language selects one at the edge,
    /// falling back to [`name`](Self::name). Additive — an item with none behaves as before.
    pub name_translations: BTreeMap<String, String>,
    /// The tax class, which the store's channel-keyed rate table turns into a rate at reprice time.
    pub tax_class_id: TaxClassId,
    /// The operational category this item reports under, or `None` if unclassified (entity 2).
    #[schema(required = true)]
    pub item_category_id: Option<ItemCategoryId>,
    /// The operational sub-category, refining the category, or `None` (entity 3).
    #[schema(required = true)]
    pub item_subcategory_id: Option<ItemSubcategoryId>,
    /// The course this item goes out on, or `None` for an item on no course
    /// ([ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md) decision 3).
    ///
    /// Carried on the item exactly as [`tax_class_id`](Self::tax_class_id) is, and for the same
    /// reason: a pizza is a main, and making a server say so on every tap would be a tap per dish
    /// for a fact the catalog already knows. `None` is every item in every store today and stays
    /// correct.
    ///
    /// A **per-line override** is deliberately not modelled. The request it would serve — *"bring my
    /// main with the starters"* — is about when the food goes, and firing already answers that;
    /// relabelling a line's course to mean "sooner" would put a timing decision inside a taxonomy.
    #[schema(required = true)]
    pub course_id: Option<CourseId>,
    /// The item's photo — a [`MediaId`] into the media library (ADR-0075), or `None`. Authoring/display
    /// only; it does not cross to the edge. A dangling ref (the asset was deleted) shows a placeholder.
    #[schema(required = true)]
    pub image_ref: Option<MediaId>,
    /// Active or archived.
    pub status: EntityStatus,
    /// Its barcodes, PLU and open price
    /// ([ADR-0222](../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
    /// decision 1): `barcodes`, `plu` and `open_price` beside the other fields, each absent when the
    /// item has none. The compiler carries them onto the [`pos_proto::MenuEntry`].
    #[serde(flatten)]
    pub codes: ItemCodes,
    /// Whether it is a combo, and the combo's own tax and void rules (ADR-0295): `kind`,
    /// `combo_tax_mode` and `combo_component_void` beside the other fields, each absent for a
    /// standard item. The compiler carries them onto the [`pos_proto::MenuEntry`].
    #[serde(flatten)]
    pub combo: ItemCombo,
}

/// A menu — a named set of placements that may **inherit** from a parent menu.
///
/// Inheritance is how a brand menu overrides a tenant standard and a store special overrides the
/// brand: the compiler folds a parent's placements under a child's, most-specific-wins. A cycle in
/// `parent_menu_id` is a configuration error the compiler rejects; the seam only stores the edge.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Menu {
    /// The menu id.
    pub menu_id: MenuId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name.
    pub name: String,
    /// The menu this one inherits from, or `None` for a root menu.
    #[schema(required = true)]
    pub parent_menu_id: Option<MenuId>,
    /// Active or archived.
    pub status: EntityStatus,
}

/// A menu section's identifier — a ULID minted at creation. A section is an authoring grouping within
/// a menu (ADR-0066 entity 7); like [`MenuId`] it never crosses the wire (the compiled `MenuBook` is a
/// flat list of entries with no sections), so its id lives beside the seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
#[schema(value_type = String)]
pub struct MenuSectionId(Ulid);

impl MenuSectionId {
    /// Wraps a ULID as a menu-section id.
    #[must_use]
    pub const fn new(ulid: Ulid) -> Self {
        Self(ulid)
    }

    /// The underlying ULID.
    #[must_use]
    pub const fn as_ulid(self) -> Ulid {
        self.0
    }
}

impl fmt::Display for MenuSectionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// A menu section — an authoring grouping within a menu (ADR-0066 entity 7), e.g. `Starters`, `Mains`,
/// `Desserts` on a single menu.
///
/// A section is where the operator organises a menu's placements for authoring and printing; a
/// [`MenuPlacement`] carries an optional `menu_section_id` naming the section it sits under. Sections
/// are **authoring-only**: the compiled `MenuBook` is a flat set of entries, so a section changes what
/// the operator sees while authoring, never what the edge is served. A [`ModifierGroup`] held the
/// same posture until [ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md) carried it
/// down; a section has not moved, because nothing at the till asks which section an item was under.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MenuSection {
    /// The section id.
    pub menu_section_id: MenuSectionId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The menu this section belongs to.
    pub menu_id: MenuId,
    /// The human name (`Starters`, `Mains`, `Desserts`).
    pub name: String,
    /// Where the section sorts within its menu, ascending. Ties break by id.
    pub sort: i32,
    /// Active or archived.
    pub status: EntityStatus,
}

/// One channel's price for a [`MenuPlacement`].
///
/// This is where dine-in ≠ takeaway ≠ delivery pricing is authored; the compiler emits one channel's
/// prices into that channel's [`pos_proto::MenuCatalog`] within the store's `MenuBook`.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ChannelPrice {
    /// The channel this price applies on. `Open`, the same shape [`pos_proto::locale::TaxRateRow`]
    /// uses, so authoring stored under a channel a later build learns still round-trips.
    pub sales_channel: Open<SalesChannel>,
    /// The price per unit on that channel. Integer [`Money`].
    pub unit_price: Money,
}

/// An item placed in a menu, with its per-channel prices — the row a compiled `MenuEntry` is made
/// from. Its identity is the pair `(menu_id, menu_item_id)`: an item appears in a menu at most once.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MenuPlacement {
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The menu this placement belongs to.
    pub menu_id: MenuId,
    /// The item placed.
    pub menu_item_id: MenuItemId,
    /// The section this placement sits under, or `None` for an unsectioned placement. Authoring-only
    /// (ADR-0066 entity 7): it groups the row for the operator, and does not reach the compiled book.
    #[schema(required = true)]
    pub menu_section_id: Option<MenuSectionId>,
    /// The item's price per channel in this menu. A channel with no row here falls to the menu's
    /// parent (inheritance) or, failing that, is not sold on that channel.
    pub prices: Vec<ChannelPrice>,
    /// Whether the item is for sale in this menu right now — the operator's *published* floor, which
    /// the edge's live-stock auto-86 (`pos-core` §8) can only push further down, never re-raise.
    pub available: bool,
    /// The weekly windows the item is sold in on this menu, in the store's local time (ADR-0292
    /// decision 3); empty means always. Compiled onto each channel's entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schema(nullable = false)]
    pub availability: Vec<PublishedSchedule>,
    /// The item's prices typed for price lists (ADR-0302 decision 1), each the per-item override
    /// on its (channel, list); empty for none, when the list's rule or the channel's price applies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schema(nullable = false)]
    pub list_prices: Vec<ListPrice>,
}

/// The most availability windows one placement carries: two a day for a week, an explicit bound.
pub const MOST_AVAILABILITY_WINDOWS: usize = 14;

/// Every reason `windows` cannot be a placement's availability (ADR-0292 decision 3): at most
/// [`MOST_AVAILABILITY_WINDOWS`], each naming at least one weekday and nothing above Sunday, local
/// minutes within a day, and a span that is not empty.
#[must_use]
pub fn availability_violations(windows: &[PublishedSchedule]) -> Vec<String> {
    let mut violations = Vec::new();
    if windows.len() > MOST_AVAILABILITY_WINDOWS {
        violations.push(format!(
            "availability takes at most {MOST_AVAILABILITY_WINDOWS} windows"
        ));
    }
    for (index, window) in windows.iter().enumerate() {
        if window.days == 0 || window.days > 0b0111_1111 {
            violations.push(format!(
                "availability[{index}].days must name at least one weekday, Monday = bit 0, \
                 Sunday = bit 6"
            ));
        }
        if window.start_minute > 1_439 || window.end_minute > 1_439 {
            violations.push(format!(
                "availability[{index}] minutes must be from 0 to 1439"
            ));
        }
        if window.start_minute == window.end_minute {
            violations.push(format!(
                "availability[{index}] must not start and end at the same minute"
            ));
        }
    }
    violations
}

/// A modifier group's identifier — a ULID minted at creation.
///
/// This is `pos-proto`'s id, not a second one. It sat here while a group was authoring-only, for the
/// reason [`MenuId`] still does: an id that never crosses the seam does not belong in the wire
/// vocabulary. [ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md) moved the group
/// itself across, so the id follows it, exactly as [`MenuItemId`] already had. Re-exported rather
/// than merely imported so every caller that says `catalog::ModifierGroupId` keeps saying it.
pub use pos_proto::ids::ModifierGroupId;

mod combo;
pub use combo::ItemCombo;
mod display;
pub use display::{DisplayCategory, DisplaySubcategory};
mod options;
pub use options::{GroupAssignment, GroupOption, OptionOverride};
mod list_prices;
pub mod negative_price;
pub mod option_rules;
pub use list_prices::{ListPrice, list_price_violations};
mod price_rules;
pub use price_rules::MenuPriceRule;

/// A modifier group — a set of modifier choices with a min/max selection rule, attached to items
/// (ADR-0066 entities 4 and 5).
///
/// A **modifier is itself an item** (a [`MenuItemId`] priced in the same money, ADR-0063), so this
/// entity needs no separate modifier type: `member_item_ids` are the items offered as choices, and
/// `attached_item_ids` are the items this group modifies (a pizza's "Size", "Extra toppings"). The
/// selection rule is `min_select..=max_select`.
///
/// This is the **authoring** shape, and it reaches a store compiled
/// ([ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md)):
/// [`crate::catalog_compiler::compile_menu`] inverts the attachment — the operator pins one group to
/// forty pizzas, the till asks the opposite question once per tap — and emits a
/// [`pos_proto::MenuModifierGroup`] carrying the rule, the name and the members, with no `tenant_id`,
/// `etag` or `status`. An archived group is simply not published.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ModifierGroup {
    /// The group id.
    pub modifier_group_id: ModifierGroupId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name (`Size`, `Extra toppings`).
    pub name: String,
    /// The minimum number of choices a guest must select (0 for optional).
    pub min_select: u16,
    /// The maximum number of choices a guest may select.
    pub max_select: u16,
    /// The items offered as choices in this group — each a modifier, i.e. an item.
    pub member_item_ids: Vec<MenuItemId>,
    /// The items this group is attached to (the products that show this modifier set).
    pub attached_item_ids: Vec<MenuItemId>,
    /// Active or archived.
    pub status: EntityStatus,
    /// How the group's choices add up to the line's price (ADR-0291 decision 7).
    pub pricing_mode: Open<GroupPricingMode>,
    /// Each choice is 1/N of one item: half-and-half (ADR-0291 decision 7).
    pub split: bool,
    /// Preset notes: printed for the kitchen, not for the guest (ADR-0291 decision 8).
    pub kitchen_only: bool,
    /// The group's name per locale, as an item carries its own.
    pub name_translations: BTreeMap<String, String>,
    /// The options with what belongs to each link (ADR-0291 decision 2), in authored order. Empty
    /// for a group authored before them, which [`ModifierGroup::effective_options`] reads from
    /// [`member_item_ids`](Self::member_item_ids).
    pub options: Vec<GroupOption>,
    /// The items the group is attached to, with each item's overrides (ADR-0291 decision 4). Empty
    /// for a group authored before them, read from [`attached_item_ids`](Self::attached_item_ids).
    pub assignments: Vec<GroupAssignment>,
}

/// A course — the **service** taxonomy, when a dish goes out
/// ([ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
///
/// Deliberately distinct from an [`ItemCategory`] (operational — what an item reports under) and from
/// a [`DisplayCategory`] (presentational — where a screen puts it). A dessert wine reports under
/// drinks and goes out with dessert, and collapsing any two of the three would make one of those
/// facts unsayable.
///
/// The `sort` is the point rather than decoration: "starter before main before dessert" is the
/// entire meaning of the grouping, and a set of names with no order is a taxonomy rather than a
/// service sequence. Ties break by id in the compiler, as everywhere else, so a re-compile of
/// unchanged authoring stays byte-identical.
///
/// Its id is [`pos_proto::ids::CourseId`], which has crossed the seam since the schema was written —
/// it is on `sales.order_line.added` and on a published routing rule. The entity is what was
/// missing.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Course {
    /// The course id.
    pub course_id: CourseId,
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The human name (`Starter`, `Main`, `Dessert`).
    pub name: String,
    /// Where it falls in the service sequence, ascending. Not unique: two courses a store considers
    /// interchangeable may share a position, and forcing an operator to renumber the whole menu to
    /// insert one between two others would be a worse rule than letting the id break the tie.
    pub sort: i32,
    /// Active or archived. An archived course is not published, the same posture an archived item
    /// and an archived modifier group already get.
    pub status: EntityStatus,
}

/// One item's button in a per-channel layout — the authoring row a compiled [`pos_proto::DisplayButton`]
/// is made from (ADR-0066 entity 12).
///
/// A "layout" is the set of these rows for a channel: the compiler groups them by
/// `(sales_channel → display category → sub-category)`, orders each group by `sort`, and emits a
/// [`pos_proto::DisplayPlan`] per channel into a [`pos_proto::LayoutBook`]. Its identity is
/// `(tenant, sales_channel, menu_item_id)` — an item has at most one button per channel. Presentation
/// only: it names an item's `menu_item_id` and where its button sits, never a price.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct LayoutButton {
    /// The owning tenant.
    pub tenant_id: TenantId,
    /// The channel this button lays out. `Open`, like [`ChannelPrice::sales_channel`].
    pub sales_channel: Open<SalesChannel>,
    /// The display category the button sits under.
    pub display_category_id: DisplayCategoryId,
    /// The sub-category within that category, or `None` for a button directly under the category.
    #[schema(required = true)]
    pub display_subcategory_id: Option<DisplaySubcategoryId>,
    /// The item this button orders — a `menu_item_id` the compiled `MenuBook` prices.
    pub menu_item_id: MenuItemId,
    /// The caption to show (may be shorter than the item's catalog name on a crowded grid).
    pub label: String,
    /// The button's grid slot on a POS terminal, or `None` for a flowing layout (tablet, QR).
    #[schema(required = true)]
    pub position: Option<GridPosition>,
    /// The display order within its group; lower comes first.
    pub sort: i32,
}

/// Persists and reads the catalog authoring model.
///
/// **Nine record-shaped entities** — item, tax class, item category and sub-category, display
/// category and sub-category, modifier group, menu, menu section — have the registry's shape:
/// `create` (a freshly-minted record, returning the [`Version`] it starts at), `list` (scoped to its
/// tenant, each row carrying the version it was read at), and `update` (applied only if the stored
/// version still equals the one the caller expected —
/// [ADR-0094](../../../docs/adr/0094-console-optimistic-concurrency.md)).
///
/// **Two carry a caller-supplied key** — a placement is identified by its `(menu_id, menu_item_id)`
/// pair and a layout button by its `(sales_channel, menu_item_id)` slot — and were single upserts
/// until [ADR-0095](../../../docs/adr/0095-conditional-writes-for-collections.md) split them the
/// same way: `create_*` inserts and refuses a key already taken, `update_*` replaces only at the
/// version the caller read. An upsert cannot tell those two intentions apart, so "add this item to
/// the menu" silently replaced the prices of one already on it. Their `list_*` carries a version per
/// row for the same reason the record-shaped reads do: it is the only place an editor can obtain the
/// token `update_*` demands.
///
/// How a page of the item master is ordered.
///
/// A closed set, and that is the point: the wire sends a token, this enum is the only thing that maps
/// a token to an `ORDER BY`, and the fragments it maps to are `&'static str` literals. No caller text
/// reaches the SQL, so there is no escaping rule for anyone to remember — the type carries the
/// guarantee.
///
/// Every variant's order is *total*: each ends with the primary key. `ORDER BY name` is no more total
/// than `ORDER BY created_at` was — two items can share a name, and a window over that tie can repeat
/// or skip a row across pages just the same. [ADR-0098](../../../docs/adr/0098-paged-admin-reads.md)
/// decision 9 applies to every sort a route offers, not only its default.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ItemSort {
    /// Newest first — the order the unpaged read has always used, and the default.
    #[default]
    Newest,
    /// By name, for finding a dish rather than reviewing recent edits.
    Name,
    /// By status, so a tenant's live menu groups apart from what it has archived.
    Status,
}

impl ItemSort {
    /// The wire token for this order, as `?sort=` sends it.
    #[must_use]
    pub const fn as_token(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Name => "name",
            Self::Status => "status",
        }
    }

    /// Reads a wire token, or `None` when it is not one this read offers.
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "newest" => Some(Self::Newest),
            "name" => Some(Self::Name),
            "status" => Some(Self::Status),
            _unknown => None,
        }
    }

    /// Every token, for the refusal that tells a caller what it may send.
    #[must_use]
    pub const fn tokens() -> &'static [&'static str] {
        &["newest", "name", "status"]
    }
}

/// What a caller wants of a page of items beyond its bounds: which rows, in what order.
///
/// Separate from [`PageRequest`] rather than folded into it. `PageRequest` is the vocabulary every
/// paged read shares, and neither the voucher nor the media read can search or sort — a caller that
/// set a search on a request those reads accept would have it silently ignored, which is the class of
/// quiet wrong answer ADR-0098 exists to prevent. A read that offers these takes them explicitly, in
/// its own type, with its own closed set of sort fields.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ItemListFilter {
    /// Case-insensitive substring the item must match, in its name or in any per-locale name.
    ///
    /// `None` matches every item. The per-locale names are searched too, because ADR-0074 exists for
    /// the reason an operator types Vietnamese: matching only the primary name would miss the search
    /// that matters most in the market this runs in.
    pub search: Option<String>,
    /// The order the page comes back in.
    pub sort: ItemSort,
    /// Whether `sort` runs the other way. `Newest` is newest-first by nature; this inverts it.
    pub descending: bool,
}

/// All reads and writes are tenant-scoped; the `store-postgres` impl is RLS-isolated by tenant, like
/// every other cloud table.
pub trait CatalogStore {
    /// Inserts an item.
    fn create_item(
        &self,
        item: &CatalogItem,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's items.
    ///
    /// Every item, unpaged, and permanently so
    /// ([ADR-0098](../../../docs/adr/0098-paged-admin-reads.md)): five of the six console consumers
    /// of `GET /admin/items` fill a picker rather than a table, and the menu compiler needs the whole
    /// item master or it compiles a menu missing whatever fell off the page.
    fn list_items(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<CatalogItem>>, CatalogStoreError>> + Send;

    /// One page of a tenant's items — those matching `filter`, in the order it asks for, with how
    /// many matched.
    ///
    /// Beside [`list_items`](Self::list_items), not replacing it: the item master runs to thousands
    /// for a chain, and the Items table is the one consumer that wants a window rather than the set.
    ///
    /// `total` counts what the filter matched, not the tenant's whole master — a pager over a search
    /// whose total came from the unfiltered table would offer pages that are empty.
    ///
    /// Every order [`ItemSort`] offers is total, ending in the primary key, per ADR-0098 decision 9.
    fn list_items_page(
        &self,
        tenant_id: TenantId,
        page: PageRequest,
        filter: &ItemListFilter,
    ) -> impl Future<Output = Result<Page<Versioned<CatalogItem>>, CatalogStoreError>> + Send;

    /// Renames an item, sets its tax class, and/or sets its status, within its tenant. Returns
    /// whether a row was found and changed.
    fn update_item(
        &self,
        item: &CatalogItem,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a tax class.
    fn create_tax_class(
        &self,
        tax_class: &TaxClass,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's tax classes.
    fn list_tax_classes(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<TaxClass>>, CatalogStoreError>> + Send;

    /// Renames a tax class and/or sets its status, within its tenant. Applies only at `expected`.
    fn update_tax_class(
        &self,
        tax_class: &TaxClass,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts an item category.
    fn create_item_category(
        &self,
        category: &ItemCategory,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's item categories.
    fn list_item_categories(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<ItemCategory>>, CatalogStoreError>> + Send;

    /// Renames an item category and/or sets its status. Applies only at `expected`.
    fn update_item_category(
        &self,
        category: &ItemCategory,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts an item sub-category under a parent category.
    fn create_item_subcategory(
        &self,
        subcategory: &ItemSubcategory,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's item sub-categories.
    fn list_item_subcategories(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<ItemSubcategory>>, CatalogStoreError>> + Send;

    /// Renames an item sub-category, (re)parents it, and/or sets its status. Applies only at
    /// `expected`.
    fn update_item_subcategory(
        &self,
        subcategory: &ItemSubcategory,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a display category.
    fn create_display_category(
        &self,
        category: &DisplayCategory,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's display categories.
    fn list_display_categories(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<DisplayCategory>>, CatalogStoreError>> + Send;

    /// Renames a display category and/or sets its status. Applies only at `expected`.
    fn update_display_category(
        &self,
        category: &DisplayCategory,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a display sub-category under a parent display category.
    fn create_display_subcategory(
        &self,
        subcategory: &DisplaySubcategory,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's display sub-categories.
    fn list_display_subcategories(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<DisplaySubcategory>>, CatalogStoreError>> + Send;

    /// Renames a display sub-category, (re)parents it, and/or sets its status. Applies only at
    /// `expected`.
    fn update_display_subcategory(
        &self,
        subcategory: &DisplaySubcategory,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a layout button, refusing if one already holds its
    /// `(tenant, sales_channel, menu_item_id)` identity.
    ///
    /// The identity is entirely caller-supplied, so the `set_layout_button` this replaced could —
    /// and did — silently overwrite the label, grid position and sort order of a button already
    /// placed on that channel for that item.
    fn create_layout_button(
        &self,
        button: &LayoutButton,
    ) -> impl Future<Output = Result<CreateOutcome, CatalogStoreError>> + Send;

    /// Replaces a layout button's presentation, only at the version the caller read it at.
    fn update_layout_button(
        &self,
        button: &LayoutButton,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Lists a tenant's layout buttons across all channels, each with the version it was read at.
    fn list_layout_buttons(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<LayoutButton>>, CatalogStoreError>> + Send;

    /// Removes a layout button by its `(tenant, sales_channel, menu_item_id)` identity. Returns
    /// whether a row was found and removed.
    fn remove_layout_button(
        &self,
        tenant_id: TenantId,
        sales_channel: Open<SalesChannel>,
        menu_item_id: MenuItemId,
    ) -> impl Future<Output = Result<bool, CatalogStoreError>> + Send;

    /// Inserts a modifier group.
    fn create_modifier_group(
        &self,
        group: &ModifierGroup,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's modifier groups.
    fn list_modifier_groups(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<ModifierGroup>>, CatalogStoreError>> + Send;

    /// Renames a modifier group, sets its selection rule, members, attachments and/or status. Returns
    /// whether a row changed.
    fn update_modifier_group(
        &self,
        group: &ModifierGroup,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a course.
    fn create_course(
        &self,
        course: &Course,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's courses.
    fn list_courses(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<Course>>, CatalogStoreError>> + Send;

    /// Renames a course, sets its position in the service sequence and/or its status. Returns
    /// whether a row changed.
    fn update_course(
        &self,
        course: &Course,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Lists a tenant's channel price rules (ADR-0292), by menu then channel.
    fn list_price_rules(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<MenuPriceRule>, CatalogStoreError>> + Send;

    /// Sets the rule for `(menu, channel, price list)`, replacing any it had.
    fn put_price_rule(
        &self,
        rule: &MenuPriceRule,
    ) -> impl Future<Output = Result<(), CatalogStoreError>> + Send;

    /// Removes the rule for `(menu, channel, price list)`; whether there was one.
    fn delete_price_rule(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
        sales_channel: &str,
        price_list_code: Option<&PriceListCode>,
    ) -> impl Future<Output = Result<bool, CatalogStoreError>> + Send;

    /// Inserts a menu.
    fn create_menu(
        &self,
        menu: &Menu,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a tenant's menus.
    fn list_menus(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<Versioned<Menu>>, CatalogStoreError>> + Send;

    /// Renames a menu, (re)sets its parent, and/or sets its status, within its tenant. Returns
    /// whether a row changed.
    fn update_menu(
        &self,
        menu: &Menu,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a menu section.
    fn create_menu_section(
        &self,
        section: &MenuSection,
    ) -> impl Future<Output = Result<Version, CatalogStoreError>> + Send;

    /// Lists a menu's sections, within its tenant.
    fn list_menu_sections(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
    ) -> impl Future<Output = Result<Vec<Versioned<MenuSection>>, CatalogStoreError>> + Send;

    /// Renames a menu section, sets its sort and/or status. Applies only at `expected`.
    fn update_menu_section(
        &self,
        section: &MenuSection,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Inserts a placement, refusing if its `(menu_id, menu_item_id)` pair is already on the menu.
    ///
    /// The pair is entirely caller-supplied, so the `set_placement` this replaced could — and did —
    /// silently overwrite the prices, section and availability of an item already on that menu.
    fn create_placement(
        &self,
        placement: &MenuPlacement,
    ) -> impl Future<Output = Result<CreateOutcome, CatalogStoreError>> + Send;

    /// Replaces a placement's section, prices and availability, only at the version the caller read.
    fn update_placement(
        &self,
        placement: &MenuPlacement,
        expected: &Version,
    ) -> impl Future<Output = Result<UpdateOutcome, CatalogStoreError>> + Send;

    /// Lists a menu's placements, within its tenant, each with the version it was read at.
    fn list_placements(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
    ) -> impl Future<Output = Result<Vec<Versioned<MenuPlacement>>, CatalogStoreError>> + Send;

    /// Removes an item from a menu. Returns whether a row was found and removed.
    fn remove_placement(
        &self,
        tenant_id: TenantId,
        menu_id: MenuId,
        menu_item_id: MenuItemId,
    ) -> impl Future<Output = Result<bool, CatalogStoreError>> + Send;
}

/// A failure of the catalog store itself — the database is unreachable.
#[derive(Debug, thiserror::Error)]
#[error("the catalog store failed: {0}")]
pub struct CatalogStoreError(String);

impl CatalogStoreError {
    /// Wraps a message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[cfg(test)]
mod tests;
