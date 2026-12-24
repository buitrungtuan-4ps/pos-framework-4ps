// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Options chosen under options: a line's choices as a tree, checked and priced by the same rules as
//! a flat list of modifiers
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decisions 5, 10 and 11).
//!
//! A choice names its item, how many, and the earlier choice it was chosen for, if any. The line's
//! own item and every chosen option are each held to their own groups: the choices made directly
//! under it, each counted once per unit of its quantity, must keep each group's rule, and they add
//! to the price by each group's pricing mode. A nested choice's addition is per one of its parent,
//! so it counts as many times as its parent does.

use pos_proto::ids::ModifierGroupId;
use pos_proto::menu::MenuCatalog;
use pos_proto::menu::ModifierChoice;
use pos_proto::money::Money;
use pos_proto::{DisplayName, MenuItemId};

use super::RepriceError;
use super::selection::{
    ModifierSelectionError, check_modifier_selection, groups_on_item, options_price,
};

/// How many items deep options nest, the line's own item included: item → option → option's
/// option (ADR-0291 decision 5). The cloud refuses an authoring write that would nest deeper.
pub const MAX_OPTION_DEPTH: usize = 3;

/// The most choices one line may carry.
pub const MAX_CHOICES: usize = 64;

/// The most units the choices of one line may add up to, each counted once per unit of its quantity
/// and of its parents': the length of the flat list the line records.
pub const MAX_CHOICE_UNITS: usize = 256;

/// One option a line asks for, before the store has priced it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestedChoice {
    /// The option's item.
    pub menu_item_id: MenuItemId,
    /// How many, per one of what it is chosen for, at least one.
    pub quantity: u16,
    /// The index of the earlier choice it is chosen for; absent for the line's own item.
    pub parent_index: Option<u16>,
}

/// Why a line's choices cannot stand, before or after the menu is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChoiceError {
    /// More than [`MAX_CHOICES`] choices, or more than [`MAX_CHOICE_UNITS`] units.
    TooMany,
    /// The choice at this index asks for none.
    NoQuantity(usize),
    /// The choice at this index names a parent that is not an earlier choice.
    UnknownParent(usize),
    /// The choice at this index nests deeper than [`MAX_OPTION_DEPTH`].
    TooDeep(usize),
    /// The flat list of modifiers sent beside the choices does not list the same items.
    FlatListDiffers,
    /// The choices under one item or option break its groups' rules.
    Selection(ModifierSelectionError),
}

impl core::fmt::Display for ChoiceError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooMany => write!(
                formatter,
                "a line carries at most {MAX_CHOICES} choices and {MAX_CHOICE_UNITS} units"
            ),
            Self::NoQuantity(index) => write!(formatter, "choice {index} asks for none"),
            Self::UnknownParent(index) => {
                write!(
                    formatter,
                    "choice {index} names a parent that is not an earlier choice"
                )
            }
            Self::TooDeep(index) => write!(
                formatter,
                "choice {index} nests options more than {MAX_OPTION_DEPTH} items deep"
            ),
            Self::FlatListDiffers => write!(
                formatter,
                "the modifiers sent beside the choices do not list the same items"
            ),
            Self::Selection(error) => write!(formatter, "{error}"),
        }
    }
}

impl core::error::Error for ChoiceError {}

/// The choices as the flat list `modifier_menu_item_ids` records: each choice, in order, once per
/// unit it is chosen for one of the line's item, its parents' quantities multiplied in.
///
/// # Errors
///
/// [`ChoiceError`] for too many choices or units, a choice of none, a parent that is not an earlier
/// choice, or nesting deeper than [`MAX_OPTION_DEPTH`].
pub fn expand_choices(choices: &[RequestedChoice]) -> Result<Vec<MenuItemId>, ChoiceError> {
    if choices.len() > MAX_CHOICES {
        return Err(ChoiceError::TooMany);
    }
    // Per choice: units per one of the line's item, and items deep, the line's own item being 1.
    let mut placed: Vec<(usize, usize)> = Vec::with_capacity(choices.len());
    let mut flat = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        if choice.quantity == 0 {
            return Err(ChoiceError::NoQuantity(index));
        }
        let own = usize::from(choice.quantity);
        let (units, depth) = match choice.parent_index.map(usize::from) {
            None => (own, 2),
            Some(parent) => {
                let &(parent_units, parent_depth) = placed
                    .get(parent)
                    .ok_or(ChoiceError::UnknownParent(index))?;
                (parent_units.saturating_mul(own), parent_depth + 1)
            }
        };
        if depth > MAX_OPTION_DEPTH {
            return Err(ChoiceError::TooDeep(index));
        }
        if flat.len().saturating_add(units) > MAX_CHOICE_UNITS {
            return Err(ChoiceError::TooMany);
        }
        flat.extend(core::iter::repeat_n(choice.menu_item_id, units));
        placed.push((units, depth));
    }
    Ok(flat)
}

/// A line's choices priced against the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PricedChoices {
    /// What the choices add to one of the line's item.
    pub total: Money,
    /// Each choice as the line records it: its group, its published price and its name.
    pub choices: Vec<ModifierChoice>,
    /// The flat list ([`expand_choices`]).
    pub modifier_menu_item_ids: Vec<MenuItemId>,
    /// The names of the flat list, index-aligned with it (ADR-0144).
    pub modifier_display_names: Vec<DisplayName>,
}

/// Checks `choices` on one of `menu_item_id` against `catalog` and prices them.
///
/// The line's item and each chosen option are held to their own groups over the choices made
/// directly under them ([`check_modifier_selection`]), so a required group on an option ("ice" on a
/// drink) cannot be skipped either. What each adds is its groups' pricing over those choices, plus
/// each child's own addition times the child's quantity.
///
/// # Errors
///
/// [`RepriceError::Choices`] for choices that cannot stand or that break a group's rule, and
/// [`RepriceError::UnknownItem`], [`RepriceError::Unavailable`] or [`RepriceError::Money`] as
/// pricing a line refuses them.
pub fn price_choices(
    catalog: &MenuCatalog,
    menu_item_id: MenuItemId,
    choices: &[RequestedChoice],
    zero: Money,
) -> Result<PricedChoices, RepriceError> {
    let modifier_menu_item_ids = expand_choices(choices).map_err(RepriceError::Choices)?;
    let recorded = recorded_choices(catalog, menu_item_id, choices)?;
    let owner_item = |owner: Option<usize>| {
        owner
            .and_then(|index| choices.get(index))
            .map_or(menu_item_id, |choice| choice.menu_item_id)
    };
    let children = |owner: Option<usize>| {
        choices
            .iter()
            .enumerate()
            .filter(move |(_, choice)| choice.parent_index.map(usize::from) == owner)
            .map(|(index, _)| index)
    };

    // What each choice adds per one of its own parent, children first: a child always comes after
    // its parent, so walking backwards meets every child before the parent that sums it.
    let mut added = vec![zero; choices.len()];
    let mut total = zero;
    for owner in (0..choices.len()).rev().map(Some).chain([None]) {
        let item = owner_item(owner);
        let mut under = Vec::new();
        let mut nested = zero;
        for child in children(owner) {
            let Some(choice) = choices.get(child) else {
                continue;
            };
            under.extend(core::iter::repeat_n(
                choice.menu_item_id,
                usize::from(choice.quantity),
            ));
            let child_added = added.get(child).copied().unwrap_or(zero);
            nested = nested.checked_add(child_added.checked_mul(i64::from(choice.quantity))?)?;
        }
        // An item with no groups takes any modifier, as before groups existed; an option with none
        // offers nothing to choose under it.
        let refused = match (owner, under.first()) {
            (Some(_), Some(first)) if groups_on_item(catalog, item).is_empty() => {
                Err(ModifierSelectionError::NotOffered(*first))
            }
            _ => check_modifier_selection(catalog, item, &under),
        };
        refused.map_err(|error| RepriceError::Choices(ChoiceError::Selection(error)))?;
        let (options, priced_as_items) = options_price(catalog, item, &under, zero)?;
        let mut sum = options.checked_add(nested)?;
        for id in priced_as_items {
            let entry = catalog.get(id).ok_or(RepriceError::UnknownItem(id))?;
            sum = sum.checked_add(entry.unit_price)?;
        }
        match owner.and_then(|index| added.get_mut(index)) {
            Some(slot) => *slot = sum,
            None => total = sum,
        }
    }

    let modifier_display_names = modifier_menu_item_ids
        .iter()
        .map(|id| {
            catalog
                .get(*id)
                .map(|entry| entry.display_name.clone())
                .ok_or(RepriceError::UnknownItem(*id))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PricedChoices {
        total,
        choices: recorded,
        modifier_menu_item_ids,
        modifier_display_names,
    })
}

/// An option as one item offers it: the group that offers it there and the price of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OfferedOption {
    /// The group on the item that offers it.
    pub modifier_group_id: ModifierGroupId,
    /// The price of one there: the option as published on that item, with the item's own
    /// overrides; a member with no option row costs its own item's price.
    pub price: Money,
}

/// How `owner` offers `option`: the first of its groups, in its order, that offers it, and the
/// price of one there. `None` when no group on `owner` offers it, or when a member with no option
/// row is not on the menu to take its price from.
///
/// This is the price a line records for the choice ([`price_choices`]), so a preview that shows
/// "Large = 46,000" and the line the store prices agree.
#[must_use]
pub fn offered_option(
    catalog: &MenuCatalog,
    owner: MenuItemId,
    option: MenuItemId,
) -> Option<OfferedOption> {
    let groups = groups_on_item(catalog, owner);
    let group = groups.iter().find(|group| group.offers(option))?;
    let price = match group.option(option) {
        Some(published) => published.price,
        None => catalog.get(option)?.unit_price,
    };
    Some(OfferedOption {
        modifier_group_id: group.group.modifier_group_id,
        price,
    })
}

/// Each choice as the line records it: the group that offers it on the item or option it is chosen
/// for, its published price there (its own item's price for a member with no option row), and its
/// name. An unknown or 86'd option refuses the line.
fn recorded_choices(
    catalog: &MenuCatalog,
    menu_item_id: MenuItemId,
    choices: &[RequestedChoice],
) -> Result<Vec<ModifierChoice>, RepriceError> {
    let mut recorded = Vec::with_capacity(choices.len());
    for choice in choices {
        let entry = catalog
            .get(choice.menu_item_id)
            .ok_or(RepriceError::UnknownItem(choice.menu_item_id))?;
        if !entry.available {
            return Err(RepriceError::Unavailable(choice.menu_item_id));
        }
        let owner = choice
            .parent_index
            .and_then(|index| choices.get(usize::from(index)))
            .map_or(menu_item_id, |parent| parent.menu_item_id);
        let offered = offered_option(catalog, owner, choice.menu_item_id);
        recorded.push(ModifierChoice {
            menu_item_id: choice.menu_item_id,
            modifier_group_id: offered.map(|option| option.modifier_group_id),
            quantity: choice.quantity,
            parent_index: choice.parent_index,
            unit_price: offered.map_or(entry.unit_price, |option| option.price),
            display_name: entry.display_name.clone(),
        });
    }
    Ok(recorded)
}

/// Whether a flat list sent beside `choices` lists the same items as their expansion, in any order.
/// An empty list always does: a device that knows the choices need not repeat them.
#[must_use]
pub fn flat_list_agrees(flat: &[MenuItemId], expanded: &[MenuItemId]) -> bool {
    if flat.is_empty() {
        return true;
    }
    let mut flat = flat.to_vec();
    let mut expanded = expanded.to_vec();
    flat.sort_unstable();
    expanded.sort_unstable();
    flat == expanded
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::ModifierGroupId;
    use pos_proto::locale::{TaxRate, TaxRateTable};
    use pos_proto::menu::{MenuCatalog, MenuEntry, MenuModifierGroup, MenuOption};
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::{DisplayName, MenuItemId, Quantity, SalesChannel, TaxClassId, Ulid};
    use proptest::prelude::*;

    use super::super::{
        ModifierSelectionError, RepriceError, RequestedLine, check_modifier_selection, reprice_line,
    };
    use super::{ChoiceError, MAX_CHOICE_UNITS, RequestedChoice, expand_choices, price_choices};

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn group(n: u128) -> ModifierGroupId {
        ModifierGroupId::new(Ulid::from_u128(n))
    }

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    fn food() -> TaxClassId {
        TaxClassId::new(Ulid::from_u128(1))
    }

    fn option(n: u128, minor: i64, max_quantity: u16) -> MenuOption {
        MenuOption {
            menu_item_id: item(n),
            price: vnd(minor),
            preselected: false,
            max_quantity,
        }
    }

    fn choice(n: u128, quantity: u16, parent_index: Option<u16>) -> RequestedChoice {
        RequestedChoice {
            menu_item_id: item(n),
            quantity,
            parent_index,
        }
    }

    /// A pizza (500, 150,000) with "Toppings" (710, up to 4): cheese (810) at 10,000 up to twice,
    /// ham (811) at 20,000, and olives (812), a member with no option row, at its item's 7,000.
    /// Cheese has its own required "Cheese kind" (711): mozzarella (820) at 3,000 or cheddar (821)
    /// at no charge.
    fn catalog() -> MenuCatalog {
        catalog_where_cheese_has_a_kind(true)
    }

    fn catalog_where_cheese_has_a_kind(kind_on_cheese: bool) -> MenuCatalog {
        let entry = |n: u128, minor: i64| {
            MenuEntry::new(
                item(n),
                DisplayName::new(format!("item {n}")),
                vnd(minor),
                food(),
            )
        };
        let mut toppings = MenuModifierGroup::new(
            group(710),
            DisplayName::new("Toppings"),
            (0, 4),
            vec![item(810), item(811), item(812)],
        );
        toppings.options = vec![option(810, 10_000, 2), option(811, 20_000, 2)];
        let mut kind = MenuModifierGroup::new(
            group(711),
            DisplayName::new("Cheese kind"),
            (1, 1),
            vec![item(820), item(821)],
        );
        kind.options = vec![option(820, 3_000, 1), option(821, 0, 1)];
        MenuCatalog::new()
            .with(entry(500, 150_000).with_modifier_groups(vec![group(710)]))
            .with(entry(810, 99_000).with_modifier_groups(if kind_on_cheese {
                vec![group(711)]
            } else {
                Vec::new()
            }))
            .with(entry(811, 99_000))
            .with(entry(812, 7_000))
            .with(entry(820, 99_000))
            .with(entry(821, 99_000))
            .with_modifier_group(toppings)
            .with_modifier_group(kind)
    }

    fn rates() -> TaxRateTable {
        TaxRateTable::new().with(food(), SalesChannel::DineIn, TaxRate::from_percent(8))
    }

    fn request(flat: Vec<MenuItemId>, choices: Vec<RequestedChoice>) -> RequestedLine {
        RequestedLine {
            menu_item_id: item(500),
            quantity: Quantity::ONE,
            modifier_menu_item_ids: flat,
            quoted_unit_price: None,
            typed_unit_price: None,
            weight_source: None,
            modifier_choices: choices,
        }
    }

    #[test]
    fn the_flat_list_counts_each_choice_per_unit_of_it_and_of_its_parents() {
        let choices = [
            choice(810, 2, None),
            choice(820, 1, Some(0)),
            choice(811, 1, None),
        ];
        assert_eq!(
            expand_choices(&choices),
            Ok(vec![item(810), item(810), item(820), item(820), item(811)])
        );
    }

    #[test]
    fn a_choice_needs_a_quantity_an_earlier_parent_and_a_bounded_depth() {
        assert_eq!(
            expand_choices(&[choice(810, 0, None)]),
            Err(ChoiceError::NoQuantity(0))
        );
        assert_eq!(
            expand_choices(&[choice(810, 1, Some(0))]),
            Err(ChoiceError::UnknownParent(0)),
            "a choice cannot be its own parent"
        );
        assert_eq!(
            expand_choices(&[choice(810, 1, Some(1)), choice(820, 1, None)]),
            Err(ChoiceError::UnknownParent(0)),
            "a parent comes first"
        );
        assert_eq!(
            expand_choices(&[
                choice(810, 1, None),
                choice(820, 1, Some(0)),
                choice(821, 1, Some(1)),
            ]),
            Err(ChoiceError::TooDeep(2)),
            "item → option → option's option, and no deeper"
        );
        let many = u16::try_from(MAX_CHOICE_UNITS).unwrap_or(u16::MAX);
        assert_eq!(
            expand_choices(&[choice(810, many, None), choice(811, 1, None)]),
            Err(ChoiceError::TooMany)
        );
    }

    #[test]
    fn a_nested_choice_adds_per_unit_of_its_parent() {
        let menu = catalog();
        // Two cheeses, each mozzarella, and an olive priced by its item.
        let choices = [
            choice(810, 2, None),
            choice(820, 1, Some(0)),
            choice(812, 1, None),
        ];
        let priced = price_choices(&menu, item(500), &choices, vnd(0)).expect("priced");
        assert_eq!(priced.total, vnd(2 * 10_000 + 2 * 3_000 + 7_000));
        let groups: Vec<_> = priced.choices.iter().map(|c| c.modifier_group_id).collect();
        assert_eq!(
            groups,
            [Some(group(710)), Some(group(711)), Some(group(710))]
        );
        let unit_prices: Vec<_> = priced.choices.iter().map(|c| c.unit_price).collect();
        assert_eq!(unit_prices, [vnd(10_000), vnd(3_000), vnd(7_000)]);
        assert_eq!(priced.modifier_display_names.len(), 5);
    }

    #[test]
    fn an_option_is_offered_at_the_price_a_line_records_for_it() {
        let menu = catalog();
        let offered = |owner, option| super::offered_option(&menu, item(owner), item(option));
        // An option row's price, a member with no row at its own item's price, nested under an
        // option, and nothing where no group offers it.
        assert_eq!(
            offered(500, 810).map(|option| (option.modifier_group_id, option.price)),
            Some((group(710), vnd(10_000)))
        );
        assert_eq!(
            offered(500, 812).map(|option| option.price),
            Some(vnd(7_000))
        );
        assert_eq!(
            offered(810, 820).map(|option| option.price),
            Some(vnd(3_000))
        );
        assert_eq!(offered(500, 820), None);
        assert_eq!(offered(811, 820), None);
        let priced =
            price_choices(&menu, item(500), &[choice(811, 1, None)], vnd(0)).expect("priced");
        assert_eq!(
            priced.choices.first().map(|choice| choice.unit_price),
            offered(500, 811).map(|option| option.price)
        );
    }

    #[test]
    fn an_options_own_required_group_holds_under_it() {
        let menu = catalog();
        assert_eq!(
            price_choices(&menu, item(500), &[choice(810, 1, None)], vnd(0)),
            Err(RepriceError::Choices(ChoiceError::Selection(
                ModifierSelectionError::GroupRuleBroken(group(711))
            )))
        );
        assert_eq!(
            price_choices(
                &menu,
                item(500),
                &[choice(811, 1, None), choice(820, 1, Some(0))],
                vnd(0)
            ),
            Err(RepriceError::Choices(ChoiceError::Selection(
                ModifierSelectionError::NotOffered(item(820))
            ))),
            "ham offers no cheese kind"
        );
    }

    #[test]
    fn a_line_prices_its_choices_and_refuses_a_flat_list_that_disagrees() {
        let menu = catalog();
        let choices = vec![choice(810, 1, None), choice(821, 1, Some(0))];
        let priced = reprice_line(
            &menu,
            &rates(),
            SalesChannel::DineIn,
            &request(vec![item(821), item(810)], choices.clone()),
        )
        .expect("the same items in any order agree");
        assert_eq!(priced.unit_price, vnd(160_000));
        assert_eq!(priced.modifier_menu_item_ids, [item(810), item(821)]);
        assert_eq!(priced.modifier_choices.len(), 2);
        assert_eq!(
            reprice_line(
                &menu,
                &rates(),
                SalesChannel::DineIn,
                &request(vec![item(811)], choices),
            ),
            Err(RepriceError::Choices(ChoiceError::FlatListDiffers))
        );
    }

    proptest! {
        /// Choices with no nesting price exactly as the flat list they expand to: one engine, two
        /// ways to ask (ADR-0291 decision 11).
        #[test]
        fn top_level_choices_price_as_their_flat_list(
            cheese in 0_u16..=2, ham in 0_u16..=2, olives in 0_u16..=2,
        ) {
            // A flat list cannot choose a cheese's kind, so the law is over a cheese without one.
            let menu = catalog_where_cheese_has_a_kind(false);
            let choices: Vec<_> = [(810, cheese), (811, ham), (812, olives)]
                .into_iter()
                .filter(|(_, quantity)| *quantity > 0)
                .map(|(n, quantity)| choice(n, quantity, None))
                .collect();
            let flat = expand_choices(&choices).unwrap_or_default();
            let as_tree = reprice_line(&menu, &rates(), SalesChannel::DineIn, &request(Vec::new(), choices));
            // A flat list's rules are checked beside its pricing, by the caller.
            let as_list = check_modifier_selection(&menu, item(500), &flat)
                .map_err(|error| RepriceError::Choices(ChoiceError::Selection(error)))
                .and_then(|()| {
                    reprice_line(&menu, &rates(), SalesChannel::DineIn, &request(flat, Vec::new()))
                });
            match (as_tree, as_list) {
                (Ok(tree), Ok(list)) => {
                    prop_assert_eq!(tree.unit_price, list.unit_price);
                    prop_assert_eq!(tree.modifier_menu_item_ids, list.modifier_menu_item_ids);
                    prop_assert_eq!(tree.modifier_display_names, list.modifier_display_names);
                }
                (Err(_), Err(_)) => {}
                (tree, list) => prop_assert!(false, "one refused and one priced: {tree:?} {list:?}"),
            }
        }
    }
}
