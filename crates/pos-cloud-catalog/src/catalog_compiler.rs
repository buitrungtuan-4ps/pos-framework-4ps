// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The menu compiler ([ADR-0066](../../../docs/adr/0066-cloud-catalog.md)).
//!
//! The keystone of the catalog: the pure function that turns the rich, normalized authoring model
//! ([`crate::catalog`]) into the flat, per-channel [`MenuBook`] the edge reprices from. It runs in the
//! cloud at publish time; the store receives only its output.
//!
//! Two things happen here, and nothing else:
//!
//! 1. **Inheritance is folded.** A menu may inherit from a parent (a brand menu over a tenant
//!    standard, a store special over the brand). The compiler walks the chain from the requested menu
//!    up through its parents and resolves each item **most-specific-wins**: the requested menu's
//!    placement for an item overrides an ancestor's.
//! 2. **Channel is chosen.** Each surviving placement carries a price per channel; the compiler emits
//!    one [`pos_proto::MenuEntry`] into each channel's [`pos_proto::MenuCatalog`], so the same item is
//!    one price dine-in and another on delivery — exactly why the compiled node is a `MenuBook` and
//!    not one catalog. An item priced on no channel sells on none; a channel priced by no item is
//!    absent from the book.
//!
//! The output is deterministic (channels ordered by their wire token, entries by item id) so a
//! re-compile of unchanged authoring produces a byte-identical snapshot — the config tree only ships
//! a new version when something actually changed. This compiles **one** menu; which menu applies to a
//! given store is a menu-assignment concern a later slice resolves, and then calls this per channel.

use std::collections::{BTreeMap, BTreeSet};

use pos_core::tree::{TreeLink, TreeRefusal, tree_change_refusal};
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{
    CourseId, DisplayCategoryId, DisplaySubcategoryId, MenuItemId, ModifierGroupId,
};
use pos_proto::menu::MAX_PRICE_LISTS;
use pos_proto::money::Money;
use pos_proto::text::DisplayName;
use pos_proto::wire_enum::WireEnum;
use pos_proto::{
    DisplayButton, DisplayCategory as ProtoDisplayCategory, DisplayPlan,
    DisplaySubcategory as ProtoDisplaySubcategory, LayoutBook, MenuBook, MenuCatalog, MenuCourse,
    MenuEntry,
};

use crate::catalog::{
    CatalogItem, Course, DisplayCategory, DisplaySubcategory, LayoutButton, Menu, MenuId,
    MenuPlacement, MenuPriceRule, ModifierGroup,
};
use crate::registry::EntityStatus;

mod options;
mod price_rules;

/// A refusal to compile a menu — a configuration error the operator must fix, distinct from a store
/// failure. Each names exactly what is wrong so a publish can report it.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CompileError {
    /// The requested menu, or one named as a parent, does not exist.
    #[error("menu {0} was not found")]
    UnknownMenu(MenuId),
    /// The inheritance chain loops back on itself.
    #[error("menu inheritance forms a cycle at {0}")]
    InheritanceCycle(MenuId),
    /// The inheritance chain holds more than [`MAX_MENU_DEPTH`] menus
    /// ([ADR-0288](../../../docs/adr/0288-a-display-category-may-have-a-parent.md) decision 5).
    #[error("menu {0} inherits through more than {MAX_MENU_DEPTH} menus")]
    InheritanceTooDeep(MenuId),
    /// The menu being compiled, or one it inherits from, is archived.
    ///
    /// The compiler already omitted archived *items*, and the asymmetry was the defect: a menu an
    /// operator had retired still compiled and still published, so "archived" meant something for
    /// one entity in this model and nothing for the other. An archived ancestor is the worse half —
    /// its prices are what a store special silently rests on, and quietly dropping them would take
    /// items off a till with nothing said.
    #[error("menu {0} is archived, so it cannot be published")]
    ArchivedMenu(MenuId),
    /// A placement prices an item that is not in the catalog — never substitute, always refuse
    /// (the same rule the store's reprice follows for an unknown item).
    #[error("a placement references item {0}, which is not in the catalog")]
    UnknownItem(MenuItemId),
    /// An option's price does not fit in 64 bits, or its item is priced in another currency than
    /// the channel ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
    #[error("option {menu_item_id} of modifier group {modifier_group_id} cannot be priced")]
    OptionPrice {
        /// The group.
        modifier_group_id: ModifierGroupId,
        /// The option's item.
        menu_item_id: MenuItemId,
    },
    /// A channel price rule would price an item beyond 64 bits or below zero
    /// ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)).
    #[error("the {sales_channel} price rule cannot price item {menu_item_id}")]
    DerivedPrice {
        /// The item.
        menu_item_id: MenuItemId,
        /// The derived channel's wire token.
        sales_channel: String,
    },
    /// The menu chain's rules name more price lists than one book carries
    /// ([ADR-0300](../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
    /// decision 3).
    #[error("the menu names {0} price lists; a menu carries at most {MAX_PRICE_LISTS}")]
    TooManyPriceLists(usize),
    /// An option of a combo's slot has neither a standalone price on the channel nor an
    /// authored `allocation_price`, so the combo's price cannot be split
    /// ([ADR-0295](../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
    /// decision 4).
    #[error(
        "combo {combo_id} cannot split its price on {sales_channel}: option {menu_item_id} of slot \
         {modifier_group_id} has no standalone price there and no allocation_price"
    )]
    ComboWithoutWeight {
        /// The combo.
        combo_id: MenuItemId,
        /// The slot.
        modifier_group_id: ModifierGroupId,
        /// The option's item.
        menu_item_id: MenuItemId,
        /// The channel's wire token.
        sales_channel: String,
    },
    /// An option of a combo's slot would take money off the combo, so the split could not take the
    /// slot's extras off its price (ADR-0291 decision 6, ADR-0295 decision 4). A slot option costs
    /// zero or more; a price that takes money off belongs on an item sold alone.
    #[error(
        "combo {combo_id} cannot offer option {menu_item_id} of slot {modifier_group_id} on \
         {sales_channel}: it is priced below zero there, and a combo's slot option costs zero or more"
    )]
    ComboNegativeOption {
        /// The combo.
        combo_id: MenuItemId,
        /// The slot.
        modifier_group_id: ModifierGroupId,
        /// The option's item.
        menu_item_id: MenuItemId,
        /// The channel's wire token.
        sales_channel: String,
    },
}

impl CompileError {
    /// The same error, naming `channel` where it names one.
    fn on_channel(self, channel: SalesChannel) -> Self {
        match self {
            Self::ComboWithoutWeight {
                combo_id,
                modifier_group_id,
                menu_item_id,
                ..
            } => Self::ComboWithoutWeight {
                combo_id,
                modifier_group_id,
                menu_item_id,
                sales_channel: channel.as_wire().to_owned(),
            },
            Self::ComboNegativeOption {
                combo_id,
                modifier_group_id,
                menu_item_id,
                ..
            } => Self::ComboNegativeOption {
                combo_id,
                modifier_group_id,
                menu_item_id,
                sales_channel: channel.as_wire().to_owned(),
            },
            other => other,
        }
    }
}

/// How many menus an inheritance chain may hold, the menu itself counting as one
/// ([ADR-0288](../../../docs/adr/0288-a-display-category-may-have-a-parent.md) decision 5).
pub const MAX_MENU_DEPTH: usize = 8;

/// Whether re-parenting `menu_id` onto `proposed_parent` would make the inheritance chain loop.
///
/// The compiler already refuses a cycle, and that was the whole defence: a cycle was **authorable**
/// from the Menus screen and only fatal later, at publish, as a `422` several screens away from the
/// dropdown that caused it. An operator who set a parent got a saved menu and a working screen, and
/// learned about it when a store failed to receive a book.
///
/// So the graph is checked at the write instead, and this is the pure half of that check. It walks
/// upward from the proposed parent through the menus as they are *stored* — the only edge that
/// changes is the one being proposed, and it is the walk's starting point — and answers yes if it
/// reaches `menu_id`. A menu proposed as its own parent is the degenerate case and is caught by the
/// same test on the first step.
///
/// The `seen` set is not belt-and-braces: the stored graph may *already* contain a cycle (this
/// check did not exist until now), and a walk over one without a visited set does not return.
#[must_use]
pub fn would_cycle(menus: &[Menu], menu_id: MenuId, proposed_parent: MenuId) -> bool {
    let parent_of: BTreeMap<MenuId, Option<MenuId>> = menus
        .iter()
        .map(|menu| (menu.menu_id, menu.parent_menu_id))
        .collect();
    let mut seen: BTreeSet<MenuId> = BTreeSet::new();
    let mut current = Some(proposed_parent);
    while let Some(id) = current {
        if id == menu_id {
            return true;
        }
        if !seen.insert(id) {
            // A pre-existing loop that does not pass through `menu_id`. Not this edit's fault, and
            // not this edit's refusal — the compiler still names it at publish.
            return false;
        }
        current = parent_of.get(&id).copied().flatten();
    }
    false
}

/// Whether giving `menu_id` the parent `proposed_parent` would make an inheritance chain longer than
/// [`MAX_MENU_DEPTH`], counting the menus that already inherit from `menu_id`.
#[must_use]
pub fn would_be_too_deep(menus: &[Menu], menu_id: MenuId, proposed_parent: MenuId) -> bool {
    let links: Vec<TreeLink<MenuId>> = menus
        .iter()
        .map(|menu| TreeLink {
            id: menu.menu_id,
            parent: menu.parent_menu_id,
        })
        .collect();
    let change = TreeLink {
        id: menu_id,
        parent: Some(proposed_parent),
    };
    tree_change_refusal(&links, change, MAX_MENU_DEPTH) == Some(TreeRefusal::TooDeep)
}

/// Compiles one menu (with its inheritance chain) into a per-channel [`MenuBook`].
///
/// `items`, `menus`, `placements` and `groups` are a tenant's whole authoring model as loaded from a
/// [`CatalogStore`](crate::catalog::CatalogStore); `root` is the menu to compile. Archived items are
/// omitted (retired, not sold); an unavailable placement compiles to a **present but 86'd** entry
/// (`available = false`), because the store distinguishes "not on the menu" from "on the menu, paused"
/// — the latter is the operator's published floor, which live stock can only lower further.
///
/// An archived **menu** is refused rather than omitted, and the asymmetry with archived items is
/// deliberate: an item missing from a book is a menu that is still coherent, whereas a menu that is
/// not there at all has no coherent compilation, and silently emitting an empty book would take a
/// store's whole till layout away without a word.
///
/// # Modifier groups
///
/// [ADR-0127](../../../docs/adr/0127-modifier-groups-reach-the-edge.md) makes this the place
/// attachment is **inverted**: the operator pins one "Size" group to forty pizzas, and the till asks
/// the opposite question once per tap — *what must I ask about this item?* — so each entry is emitted
/// carrying the ids of the groups attached to it, and the groups themselves are carried once on the
/// catalog rather than forty times inside the entries.
///
/// Three things are dropped on the way down, each per channel, because a group is only a rule about
/// things this channel actually sells:
///
///   * an **archived** group is not published at all (ADR-0127 decision 2, the same posture an
///     archived item gets);
///   * a **member this channel does not price** is not offered on it — a modifier is an ordinary item
///     (ADR-0066 entity 4), so an id with no entry beside it is a button the till cannot price, and
///     delivery legitimately prices fewer sizes than dine-in;
///   * a group left with **no member, or fewer than `min_select` of them**, is not published on that
///     channel and its id is stripped from the entries there. Publishing a rule that cannot be
///     satisfied would not make the store ask a better question — it would take the item off sale on
///     that channel entirely, which is a worse answer than the one the till gives today. The check is
///     forgiving for [`compile_layout_book`]'s reason and not [`CompileError::UnknownItem`]'s: an
///     unpriced member is a pricing gap in one channel, not a reference to something that is not
///     there.
///
/// The group's `display_name_translations` are empty because the authoring model has no per-locale
/// name for a group yet; the field is carried so adding them later changes no shape.
///
/// # Courses
///
/// [ADR-0130](../../../docs/adr/0130-a-course-is-something-the-catalog-names.md) carries the same
/// shape for a second entity: the item declares its course, the courses themselves ride once on the
/// catalog, and the till groups an order into starters, mains and desserts without a second read.
/// **In service order**, ties broken by id — the order is the entity's whole meaning, and a caller
/// that had to sort it again would eventually not.
///
/// Two things are dropped, mirroring the groups above and deliberately not inventing a third rule:
///
///   * an **archived** course is not published, and an entry naming one is emitted with no course
///     rather than refused;
///   * a course **no entry on this channel names** is not published either, so a channel's book never
///     lists a course nothing on it goes out on.
///
/// The `course_id` goes wherever the course went, exactly as a group's id does, so an entry never
/// names a course its own catalog does not carry. [`MenuCatalog::course_for`] answering `None` for a
/// dangling id is the safety net for a partial sync, not licence to publish a book that disagrees
/// with itself.
///
/// The course's `display_name_translations` are empty for the group's reason: the authoring model has
/// no per-locale name for a course yet, and the field is carried so adding one changes no shape.
///
/// # Errors
///
/// [`CompileError`] when a menu or a parent is missing, any menu in the chain is archived, the
/// inheritance chain cycles, or a placement prices an item the catalog does not carry.
pub fn compile_menu(
    items: &[CatalogItem],
    menus: &[Menu],
    placements: &[MenuPlacement],
    groups: &[ModifierGroup],
    courses: &[Course],
    root: MenuId,
) -> Result<MenuBook, CompileError> {
    compile_menu_with_rules(items, menus, placements, (groups, courses), &[], root)
}

/// [`compile_menu`], with the tenant's channel price `rules`
/// ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)):
/// a placement with no typed price on a channel a rule derives takes the rule's price from its
/// typed base-channel price. The most specific menu's rule for a channel wins along the chain.
///
/// # Errors
///
/// As [`compile_menu`], and [`CompileError::DerivedPrice`] when a derived price does not fit or
/// would be below zero.
pub fn compile_menu_with_rules(
    items: &[CatalogItem],
    menus: &[Menu],
    placements: &[MenuPlacement],
    (groups, courses): (&[ModifierGroup], &[Course]),
    rules: &[MenuPriceRule],
    root: MenuId,
) -> Result<MenuBook, CompileError> {
    let item_by_id: BTreeMap<MenuItemId, &CatalogItem> =
        items.iter().map(|item| (item.menu_item_id, item)).collect();
    let menu_by_id: BTreeMap<MenuId, &Menu> =
        menus.iter().map(|menu| (menu.menu_id, menu)).collect();
    let (groups_by_item, group_by_id) = active_groups(groups);
    // Active courses only. An archived one is not published and an entry that still names it is
    // emitted with no course — the posture an archived group already gets, rather than a third rule.
    let course_by_id: BTreeMap<CourseId, &Course> = courses
        .iter()
        .filter(|course| course.status != EntityStatus::Archived)
        .map(|course| (course.course_id, course))
        .collect();

    let chain = menu_chain(&menu_by_id, root)?;
    let typed = resolve_placements(&chain, placements);
    let derived = price_rules::with_derived_prices(&chain, &typed, rules)?;
    let resolved: BTreeMap<MenuItemId, &MenuPlacement> = derived
        .iter()
        .map(|(id, placement)| (*id, placement))
        .collect();
    let by_channel = entries_by_channel(&resolved, &item_by_id, &groups_by_item, &course_by_id)?;
    // The book names the menu it came from, so the console can tell which menu a store runs and
    // preview it (ADR-0267).
    let context = options::GroupContext {
        group_by_id: &group_by_id,
        groups_by_item: &groups_by_item,
        item_by_id: &item_by_id,
        course_by_id: &course_by_id,
    };
    let mut book = menu_book(by_channel, &context)?.with_menu_id(root.as_ulid());
    // Each price list's catalog is its channel's, compiled the same way from the list's prices
    // (ADR-0300 decision 3).
    for (channel, code, placements) in
        price_rules::price_list_placements(&chain, &typed, &derived, rules)?
    {
        let placements = placements
            .iter()
            .map(|(id, placement)| (*id, placement))
            .collect();
        let entries = entries_by_channel(&placements, &item_by_id, &groups_by_item, &course_by_id)?;
        let catalog = menu_book(entries, &context)?.catalog_for(channel).clone();
        book = book.with_price_list(channel, code, catalog);
    }
    Ok(book)
}

/// Item -> the active groups pinned to it, each keyed by its place on the item, and the active
/// groups by id.
type ActiveGroups<'a> = (
    BTreeMap<MenuItemId, BTreeSet<(i32, ModifierGroupId)>>,
    BTreeMap<ModifierGroupId, &'a ModifierGroup>,
);

/// A channel's compiled entries, keyed by the channel's wire token for a stable book order.
type ChannelEntries = BTreeMap<&'static str, (SalesChannel, Vec<MenuEntry>)>;

/// The active groups, and the inversion built once: item -> the groups pinned to it.
fn active_groups(groups: &[ModifierGroup]) -> ActiveGroups<'_> {
    // A `BTreeSet` keyed by (sort, id) so an entry's ids come out in the order the operator set
    // (ADR-0291 decision 9), ties by id however the attachments were listed, which is what keeps a
    // re-compile of unchanged authoring byte-identical. A group authored before sorts at 0.
    let mut groups_by_item: BTreeMap<MenuItemId, BTreeSet<(i32, ModifierGroupId)>> =
        BTreeMap::new();
    let mut group_by_id: BTreeMap<ModifierGroupId, &ModifierGroup> = BTreeMap::new();
    for group in groups
        .iter()
        .filter(|group| group.status != EntityStatus::Archived)
    {
        group_by_id.insert(group.modifier_group_id, group);
        for assignment in group.effective_assignments() {
            groups_by_item
                .entry(assignment.menu_item_id)
                .or_default()
                .insert((assignment.sort, group.modifier_group_id));
        }
    }
    (groups_by_item, group_by_id)
}

/// The chain from the requested menu up through its parents, most-specific first.
fn menu_chain(
    menu_by_id: &BTreeMap<MenuId, &Menu>,
    root: MenuId,
) -> Result<Vec<MenuId>, CompileError> {
    let mut chain: Vec<MenuId> = Vec::new();
    let mut seen: BTreeSet<MenuId> = BTreeSet::new();
    let mut current = Some(root);
    while let Some(id) = current {
        if !seen.insert(id) {
            return Err(CompileError::InheritanceCycle(id));
        }
        if chain.len() == MAX_MENU_DEPTH {
            return Err(CompileError::InheritanceTooDeep(root));
        }
        let menu = menu_by_id.get(&id).ok_or(CompileError::UnknownMenu(id))?;
        // Every menu in the chain, not just the root. A store special inheriting from an archived
        // brand menu is the case that matters: the special looks fine, and the prices it does not
        // restate come from a menu nobody meant to be live.
        if menu.status == EntityStatus::Archived {
            return Err(CompileError::ArchivedMenu(id));
        }
        chain.push(id);
        current = menu.parent_menu_id;
    }
    Ok(chain)
}

/// Each item's most-specific placement along `chain`: the requested menu wins over an ancestor.
fn resolve_placements<'a>(
    chain: &[MenuId],
    placements: &'a [MenuPlacement],
) -> BTreeMap<MenuItemId, &'a MenuPlacement> {
    // Group placements by menu_id first to avoid O(chain_depth * placements) scanning.
    let mut placements_by_menu: BTreeMap<MenuId, Vec<&MenuPlacement>> = BTreeMap::new();
    for placement in placements {
        placements_by_menu
            .entry(placement.menu_id)
            .or_default()
            .push(placement);
    }

    let mut resolved: BTreeMap<MenuItemId, &MenuPlacement> = BTreeMap::new();
    for menu_id in chain {
        if let Some(menu_placements) = placements_by_menu.get(menu_id) {
            for placement in menu_placements {
                resolved.entry(placement.menu_item_id).or_insert(placement);
            }
        }
    }
    resolved
}

/// An entry per (item, priced channel), skipping an archived item and a price on an unrecognised or
/// unspecified channel.
///
/// `resolved` iterates in item-id order, so a channel's entries come out sorted.
fn entries_by_channel(
    resolved: &BTreeMap<MenuItemId, &MenuPlacement>,
    item_by_id: &BTreeMap<MenuItemId, &CatalogItem>,
    groups_by_item: &BTreeMap<MenuItemId, BTreeSet<(i32, ModifierGroupId)>>,
    course_by_id: &BTreeMap<CourseId, &Course>,
) -> Result<ChannelEntries, CompileError> {
    let mut by_channel = ChannelEntries::new();
    for (item_id, placement) in resolved {
        let item = item_by_id
            .get(item_id)
            .ok_or(CompileError::UnknownItem(*item_id))?;
        if item.status == EntityStatus::Archived {
            continue;
        }
        for price in &placement.prices {
            if price.sales_channel.is_unrecognised() {
                continue;
            }
            let channel = price.sales_channel.known();
            if channel == <SalesChannel as WireEnum>::UNSPECIFIED {
                continue;
            }
            let mut entry = compiled_entry(
                item,
                price.unit_price,
                placement.available,
                groups_by_item.get(item_id),
                course_by_id,
            );
            // The windows the item is sold in ride on every channel's entry (ADR-0292 decision 3).
            entry.availability.clone_from(&placement.availability);
            by_channel
                .entry(channel.as_wire())
                .or_insert_with(|| (channel, Vec::new()))
                .1
                .push(entry);
        }
    }
    Ok(by_channel)
}

/// The book: each channel's entries with the groups and courses they publish.
fn menu_book(
    by_channel: ChannelEntries,
    context: &options::GroupContext<'_>,
) -> Result<MenuBook, CompileError> {
    let mut book = MenuBook::new();
    for (_wire, (channel, mut entries)) in by_channel {
        let published = options::publishable_groups(&mut entries, context)
            .map_err(|error| error.on_channel(channel))?;
        let served = publishable_courses(&entries, context.course_by_id);
        let mut catalog = MenuCatalog::from_items(entries);
        for group in published {
            catalog = catalog.with_modifier_group(group);
        }
        for course in served {
            catalog = catalog.with_course(course);
        }
        book = book.with(channel, catalog);
    }
    Ok(book)
}

/// One channel's publishable courses, in service order, ties broken by id.
///
/// Only the courses this channel's entries actually name: a book that listed "Dessert" on a delivery
/// channel that prices no dessert would put an empty heading on the till, and the till would have to
/// learn to hide it. Takes `entries` by shared reference where [`publishable_groups`] takes them
/// mutably, because an entry's `course_id` was already resolved against the active courses as it was
/// built — a course cannot become unpublishable later the way a group can when its last priced member
/// turns out to be missing.
fn publishable_courses(
    entries: &[MenuEntry],
    course_by_id: &BTreeMap<CourseId, &Course>,
) -> Vec<MenuCourse> {
    let named: BTreeSet<CourseId> = entries.iter().filter_map(|entry| entry.course_id).collect();
    let mut published: Vec<MenuCourse> = named
        .iter()
        .filter_map(|course_id| course_by_id.get(course_id).copied())
        .map(|course| {
            MenuCourse::new(
                course.course_id,
                DisplayName::new(course.name.as_str()),
                course.sort,
            )
        })
        .collect();
    // The sequence is the point. `named` is already in id order, so sorting by `sort` alone would
    // leave ties in id order anyway — the key is spelled out because a reader should not have to
    // know that to trust a re-compile is byte-identical.
    published.sort_by_key(|course| (course.sort, course.course_id));
    published
}

/// One authoring item, priced for one channel, as the compiled book carries it.
///
/// Extracted from [`compile_menu`]'s emit loop because it is the one place the authoring model and
/// the wire shape meet: every field a store reads about an item is decided here, and the loop around
/// it is only about *which* (item, channel) pairs exist.
///
/// The ids it carries are resolved against what this tenant actually has — a group pinned to the item
/// and a course the tenant still carries — so a channel's later pass has only to drop what the
/// channel cannot serve, never to discover a reference that was never valid.
fn compiled_entry(
    item: &CatalogItem,
    unit_price: Money,
    available: bool,
    attached: Option<&BTreeSet<(i32, ModifierGroupId)>>,
    course_by_id: &BTreeMap<CourseId, &Course>,
) -> MenuEntry {
    MenuEntry {
        menu_item_id: item.menu_item_id,
        display_name: DisplayName::new(item.name.as_str()),
        display_name_translations: item
            .name_translations
            .iter()
            .map(|(locale, translated)| (locale.clone(), DisplayName::new(translated.as_str())))
            .collect(),
        unit_price,
        tax_class_id: item.tax_class_id,
        available,
        modifier_group_ids: attached
            .map(|ids| ids.iter().map(|(_sort, id)| *id).collect())
            .unwrap_or_default(),
        // An archived course and a course the tenant does not carry at all are the same answer here,
        // so the two cannot drift into different behaviour later.
        course_id: item
            .course_id
            .filter(|course_id| course_by_id.contains_key(course_id)),
        codes: item.codes.clone(),
        standalone: true,
        modifier_assignments: Vec::new(),
        availability: Vec::new(),
        kind: item.combo.kind.clone(),
        combo_tax_mode: item.combo.combo_tax_mode.clone(),
        combo_component_void: item.combo.combo_component_void.clone(),
    }
}

/// Compiles a tenant's display taxonomy and layout buttons into a per-channel [`LayoutBook`] — the
/// `layout` config node the POS / tablet / QR UI reads and the domain never does.
///
/// The layout twin of [`compile_menu`]: the same pure, deterministic move, on the presentation side.
/// Buttons are grouped `channel → display category → sub-category`, each group ordered by the button's
/// `sort` (ties broken by item id for determinism), and emitted as a [`DisplayPlan`] per channel.
///
/// It is **forgiving by design**, because a layout references two taxonomies that a person edits
/// independently: a button whose display category or sub-category is missing or archived is simply
/// **skipped** (the item just shows no button on that channel), rather than failing the whole publish
/// — the opposite of [`compile_menu`]'s refuse-on-unknown-item stance, because a stale button is a
/// presentation gap, not a pricing error. A button on an unrecognised or unspecified channel is
/// skipped too. Categories appear in ascending order of their buttons' minimum `sort`, so the plan is
/// stable across re-compiles.
#[must_use]
pub fn compile_layout_book(
    display_categories: &[DisplayCategory],
    display_subcategories: &[DisplaySubcategory],
    buttons: &[LayoutButton],
) -> LayoutBook {
    // Active taxonomy only; an archived grouping drops its buttons.
    let active_categories: BTreeMap<DisplayCategoryId, &DisplayCategory> = display_categories
        .iter()
        .filter(|category| category.status != EntityStatus::Archived)
        .map(|category| (category.display_category_id, category))
        .collect();
    let active_subcategories: BTreeMap<DisplaySubcategoryId, &DisplaySubcategory> =
        display_subcategories
            .iter()
            .filter(|subcategory| subcategory.status != EntityStatus::Archived)
            .map(|subcategory| (subcategory.display_subcategory_id, subcategory))
            .collect();

    let mut book = LayoutBook::new();
    for (_wire, (channel, channel_buttons)) in
        placeable_buttons(buttons, &active_categories, &active_subcategories)
    {
        let plan = display_plan(channel_buttons, &active_categories, &active_subcategories);
        book = book.with(channel, plan);
    }
    book
}

/// The usable buttons grouped by channel (wire token → known channel), preserving the sort key.
fn placeable_buttons<'a>(
    buttons: &'a [LayoutButton],
    active_categories: &BTreeMap<DisplayCategoryId, &DisplayCategory>,
    active_subcategories: &BTreeMap<DisplaySubcategoryId, &DisplaySubcategory>,
) -> BTreeMap<&'static str, (SalesChannel, Vec<&'a LayoutButton>)> {
    let mut by_channel: BTreeMap<&'static str, (SalesChannel, Vec<&LayoutButton>)> =
        BTreeMap::new();
    for button in buttons {
        if button.sales_channel.is_unrecognised() {
            continue;
        }
        let channel = button.sales_channel.known();
        if channel == <SalesChannel as WireEnum>::UNSPECIFIED {
            continue;
        }
        if !active_categories.contains_key(&button.display_category_id) {
            continue;
        }
        // A named sub-category must exist, be active, and belong to the button's category.
        if let Some(subcategory_id) = button.display_subcategory_id {
            match active_subcategories.get(&subcategory_id) {
                Some(subcategory)
                    if subcategory.display_category_id == button.display_category_id => {}
                _ => continue,
            }
        }
        by_channel
            .entry(channel.as_wire())
            .or_insert_with(|| (channel, Vec::new()))
            .1
            .push(button);
    }
    by_channel
}

/// One channel's plan: its buttons by sort, then item id, under their categories as a tree
/// ([ADR-0288](../../../docs/adr/0288-a-display-category-may-have-a-parent.md)).
///
/// Siblings come in ascending order of their own `sort`
/// ([ADR-0312](../../../docs/adr/0312-the-order-screens-menu-is-arranged-in-the-catalog-and-drawn-per-device-class-from-the-package.md)
/// decision 1), then of the smallest `(sort, item id)` among the buttons in their subtree, which for
/// a tenant that orders no category, and whose categories are all at the top, is exactly the order a
/// category's first button gave before. A category with no button anywhere below it is left out.
///
/// The tree is read from the roots down, so a category whose parent is archived or unknown, or that
/// sits on a cycle, is never reached and is skipped with its buttons, as an archived one is. The walk
/// stops at [`MAX_DISPLAY_DEPTH`], which also bounds the recursion.
fn display_plan(
    mut channel_buttons: Vec<&LayoutButton>,
    active_categories: &BTreeMap<DisplayCategoryId, &DisplayCategory>,
    active_subcategories: &BTreeMap<DisplaySubcategoryId, &DisplaySubcategory>,
) -> DisplayPlan {
    // Deterministic order: by sort, then by item id to break ties.
    channel_buttons.sort_by(|a, b| {
        a.sort
            .cmp(&b.sort)
            .then(a.menu_item_id.cmp(&b.menu_item_id))
    });
    let mut by_category: BTreeMap<DisplayCategoryId, Vec<&LayoutButton>> = BTreeMap::new();
    for button in channel_buttons {
        by_category
            .entry(button.display_category_id)
            .or_default()
            .push(button);
    }
    let mut roots: Vec<DisplayCategoryId> = Vec::new();
    let mut children: BTreeMap<DisplayCategoryId, Vec<DisplayCategoryId>> = BTreeMap::new();
    for (id, category) in active_categories {
        match category.parent_display_category_id {
            None => roots.push(*id),
            Some(parent) if parent != *id && active_categories.contains_key(&parent) => {
                children.entry(parent).or_default().push(*id);
            }
            Some(_) => {}
        }
    }
    let tree = LayoutTree {
        categories: active_categories,
        subcategories: active_subcategories,
        buttons: &by_category,
        children: &children,
    };
    let mut plan = DisplayPlan::new();
    for (_key, mut root) in tree.ordered(&roots, 1) {
        // A till that predates `children` reads only `subcategories`: mirror each child there, with
        // its whole subtree's buttons, so that till still shows every button (ADR-0288 decision 3).
        let mirrored: Vec<ProtoDisplaySubcategory> = root
            .children
            .iter()
            .map(|child| ProtoDisplaySubcategory {
                display_subcategory_id: DisplaySubcategoryId::new(
                    child.display_category_id.as_ulid(),
                ),
                name: child.name.clone(),
                buttons: subtree_buttons(child),
            })
            .collect();
        root.subcategories.extend(mirrored);
        plan = plan.with(root);
    }
    plan
}

/// How deep the display tree goes, the top counting as one
/// ([ADR-0288](../../../docs/adr/0288-a-display-category-may-have-a-parent.md)).
pub const MAX_DISPLAY_DEPTH: usize = 4;

/// One channel's display taxonomy, read for compiling its tree.
struct LayoutTree<'a> {
    categories: &'a BTreeMap<DisplayCategoryId, &'a DisplayCategory>,
    subcategories: &'a BTreeMap<DisplaySubcategoryId, &'a DisplaySubcategory>,
    buttons: &'a BTreeMap<DisplayCategoryId, Vec<&'a LayoutButton>>,
    children: &'a BTreeMap<DisplayCategoryId, Vec<DisplayCategoryId>>,
}

/// The smallest `(sort, item id)` among the buttons in a category's subtree.
type ButtonKey = (i32, MenuItemId);

/// The order key of a compiled category: its own `sort`, then its subtree's [`ButtonKey`].
type OrderKey = (i32, ButtonKey);

impl LayoutTree<'_> {
    /// `ids` compiled at `level`, the empty ones left out, in display order with their keys.
    fn ordered(
        &self,
        ids: &[DisplayCategoryId],
        level: usize,
    ) -> Vec<(OrderKey, ProtoDisplayCategory)> {
        if level > MAX_DISPLAY_DEPTH {
            return Vec::new();
        }
        let mut compiled: Vec<(OrderKey, ProtoDisplayCategory)> = ids
            .iter()
            .filter_map(|id| self.compile(*id, level))
            .collect();
        compiled.sort_by(|(a, x), (b, y)| {
            a.cmp(b)
                .then(x.display_category_id.cmp(&y.display_category_id))
        });
        compiled
    }

    /// One category with its subtree, or `None` when nothing below it has a button.
    fn compile(
        &self,
        id: DisplayCategoryId,
        level: usize,
    ) -> Option<(OrderKey, ProtoDisplayCategory)> {
        let category = self.categories.get(&id)?;
        let group: &[&LayoutButton] = self.buttons.get(&id).map_or(&[], Vec::as_slice);
        let children = self.ordered(self.children.get(&id).map_or(&[], Vec::as_slice), level + 1);
        let own_key = group
            .first()
            .map(|button| (button.sort, button.menu_item_id));
        let buttons_key = own_key
            .into_iter()
            .chain(children.iter().map(|((_sort, key), _child)| *key))
            .min()?;
        let key = (category.sort, buttons_key);
        let mut compiled = display_category(category, group, self.subcategories);
        compiled.children = children.into_iter().map(|(_key, child)| child).collect();
        Some((key, compiled))
    }
}

/// Every button in `category`'s subtree, in tree order: its own, its sub-categories', then each
/// child's.
fn subtree_buttons(category: &ProtoDisplayCategory) -> Vec<DisplayButton> {
    let mut buttons = category.buttons.clone();
    for subcategory in &category.subcategories {
        buttons.extend(subcategory.buttons.iter().cloned());
    }
    for child in &category.children {
        buttons.extend(subtree_buttons(child));
    }
    buttons
}

/// One category of a plan: the buttons placed directly under it, then its sub-categories in the
/// order their first button appears. `group` is the category's buttons, already in display order.
fn display_category(
    category: &DisplayCategory,
    group: &[&LayoutButton],
    active_subcategories: &BTreeMap<DisplaySubcategoryId, &DisplaySubcategory>,
) -> ProtoDisplayCategory {
    // Buttons placed directly under the category (no sub-category).
    let direct: Vec<DisplayButton> = group
        .iter()
        .filter(|button| button.display_subcategory_id.is_none())
        .map(|button| proto_button(button))
        .collect();

    // Sub-categories, in the order their first button appears.
    let mut subcategory_order: Vec<DisplaySubcategoryId> = Vec::new();
    for button in group {
        if let Some(id) = button.display_subcategory_id
            && !subcategory_order.contains(&id)
        {
            subcategory_order.push(id);
        }
    }
    let subcategories: Vec<ProtoDisplaySubcategory> = subcategory_order
        .into_iter()
        .filter_map(|subcategory_id| {
            let subcategory = active_subcategories.get(&subcategory_id)?;
            let sub_buttons: Vec<DisplayButton> = group
                .iter()
                .filter(|button| button.display_subcategory_id == Some(subcategory_id))
                .map(|button| proto_button(button))
                .collect();
            Some(ProtoDisplaySubcategory {
                display_subcategory_id: subcategory_id,
                name: DisplayName::new(subcategory.name.as_str()),
                buttons: sub_buttons,
            })
        })
        .collect();

    ProtoDisplayCategory {
        display_category_id: category.display_category_id,
        name: DisplayName::new(category.name.as_str()),
        buttons: direct,
        subcategories,
        children: Vec::new(),
    }
}

/// A compiled [`DisplayButton`] from an authoring [`LayoutButton`].
fn proto_button(button: &LayoutButton) -> DisplayButton {
    DisplayButton {
        menu_item_id: button.menu_item_id,
        label: DisplayName::new(button.label.as_str()),
        position: button.position,
    }
}

#[cfg(test)]
mod tests;
