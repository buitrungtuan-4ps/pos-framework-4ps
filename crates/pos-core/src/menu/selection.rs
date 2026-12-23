// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A line's chosen modifiers against its item's groups: whether they keep the rules, and what they
//! add to the price ([ADR-0127](../../../../docs/adr/0127-modifier-groups-reach-the-edge.md)
//! decision 5, [ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decisions 3, 4, 7 and 11).
//!
//! One rule for every way a line arrives — till, table, counter, QR, kiosk, the partner API and the
//! marketplaces ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4) — so a required choice cannot be skipped, nor an option priced differently, by
//! whichever path forgot.
//!
//! A choice is counted once per time it is listed: "2 × cheese" is the cheese listed twice.

use pos_proto::MenuItemId;
use pos_proto::ids::ModifierGroupId;
use pos_proto::menu::{GroupPricingMode, MenuCatalog, MenuModifierGroup, MenuOption};
use pos_proto::money::{Money, MoneyError};

/// Why a line's chosen modifiers break the rules its item's groups set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModifierSelectionError {
    /// Too few or too many choices from this group, on this item.
    GroupRuleBroken(ModifierGroupId),
    /// A modifier that none of the item's groups offers.
    NotOffered(MenuItemId),
    /// One option chosen more times than it may be.
    TooMany(MenuItemId),
}

impl core::fmt::Display for ModifierSelectionError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::GroupRuleBroken(id) => {
                write!(formatter, "the choices break modifier group {id}'s rule")
            }
            Self::NotOffered(id) => write!(formatter, "no group of the item offers modifier {id}"),
            Self::TooMany(id) => {
                write!(formatter, "modifier {id} is chosen more times than allowed")
            }
        }
    }
}

impl core::error::Error for ModifierSelectionError {}

/// One group as it stands on one item: its counts and its options, the item's overrides applied.
pub(super) struct GroupOnItem<'a> {
    pub(super) group: &'a MenuModifierGroup,
    min_select: u16,
    max_select: u16,
    overrides: &'a [MenuOption],
}

impl GroupOnItem<'_> {
    pub(super) fn offers(&self, id: MenuItemId) -> bool {
        self.group.member_menu_item_ids.contains(&id)
    }

    /// The option as it stands on this item, or `None` for a group authored before options.
    pub(super) fn option(&self, id: MenuItemId) -> Option<&MenuOption> {
        self.overrides
            .iter()
            .chain(self.group.options.iter())
            .find(|option| option.menu_item_id == id)
    }
}

/// The groups `menu_item_id` attaches, in its order, each with the item's own rule.
pub(super) fn groups_on_item(
    catalog: &MenuCatalog,
    menu_item_id: MenuItemId,
) -> Vec<GroupOnItem<'_>> {
    let assignments = catalog
        .get(menu_item_id)
        .map(|entry| entry.modifier_assignments.as_slice())
        .unwrap_or_default();
    catalog
        .groups_for(menu_item_id)
        .into_iter()
        .map(|group| {
            let own = assignments
                .iter()
                .find(|assignment| assignment.modifier_group_id == group.modifier_group_id);
            GroupOnItem {
                group,
                min_select: own.map_or(group.min_select, |own| own.min_select),
                max_select: own.map_or(group.max_select, |own| own.max_select),
                overrides: own.map_or(&[], |own| own.option_overrides.as_slice()),
            }
        })
        .collect()
}

/// Whether `modifiers` satisfy every group the item `menu_item_id` attaches in `catalog`: each
/// group's `min_select..=max_select` as the item sets it, each option within its `max_quantity`,
/// and every modifier offered by one of them.
///
/// **An item that attaches no group is unconfigured, not empty-handed**: its modifiers are accepted
/// as they were before groups existed, and pricing still refuses one the store does not sell.
///
/// # Errors
///
/// [`ModifierSelectionError`] naming the first group whose rule is broken, the first option chosen
/// too often, or the first modifier no group offers.
pub fn check_modifier_selection(
    catalog: &MenuCatalog,
    menu_item_id: MenuItemId,
    modifiers: &[MenuItemId],
) -> Result<(), ModifierSelectionError> {
    let groups = groups_on_item(catalog, menu_item_id);
    if groups.is_empty() {
        return Ok(());
    }
    for on_item in &groups {
        let count = modifiers.iter().filter(|id| on_item.offers(**id)).count();
        let count = u16::try_from(count).unwrap_or(u16::MAX);
        if count < on_item.min_select || count > on_item.max_select {
            return Err(ModifierSelectionError::GroupRuleBroken(
                on_item.group.modifier_group_id,
            ));
        }
    }
    for id in modifiers {
        let Some(on_item) = groups.iter().find(|on_item| on_item.offers(*id)) else {
            return Err(ModifierSelectionError::NotOffered(*id));
        };
        let listed = modifiers.iter().filter(|each| *each == id).count();
        if on_item
            .option(*id)
            .is_some_and(|option| listed > usize::from(option.max_quantity))
        {
            return Err(ModifierSelectionError::TooMany(*id));
        }
    }
    Ok(())
}

/// What the options among `modifiers` add to one unit of `menu_item_id`, and the modifiers whose
/// price is their own catalog entry's (a group authored before options, or an item with no group),
/// which the caller adds itself, as before.
///
/// Each group adds by its pricing mode over the prices of its chosen options, each counted once per
/// time it is listed: `SUM` adds them, `MAX` takes the dearest, `AVERAGE_ROUND_UP` takes the mean
/// rounded up to the minor unit.
pub(super) fn options_price(
    catalog: &MenuCatalog,
    menu_item_id: MenuItemId,
    modifiers: &[MenuItemId],
    zero: Money,
) -> Result<(Money, Vec<MenuItemId>), MoneyError> {
    let groups = groups_on_item(catalog, menu_item_id);
    let mut total = zero;
    let mut legacy = Vec::new();
    let mut claimed = vec![false; modifiers.len()];
    for on_item in &groups {
        let mut prices = Vec::new();
        for (id, slot) in modifiers.iter().zip(claimed.iter_mut()) {
            if *slot || !on_item.offers(*id) {
                continue;
            }
            *slot = true;
            match on_item.option(*id) {
                Some(option) => prices.push(option.price),
                None => legacy.push(*id),
            }
        }
        total = total.checked_add(group_price(on_item.group, &prices, zero)?)?;
    }
    legacy.extend(
        modifiers
            .iter()
            .zip(claimed.iter())
            .filter(|(_, claimed)| !**claimed)
            .map(|(id, _)| *id),
    );
    Ok((total, legacy))
}

/// One group's addition over its chosen options' prices.
fn group_price(
    group: &MenuModifierGroup,
    prices: &[Money],
    zero: Money,
) -> Result<Money, MoneyError> {
    let sum = prices
        .iter()
        .try_fold(zero, |sum, price| sum.checked_add(*price))?;
    let mode = if group.pricing_mode.is_unrecognised() {
        GroupPricingMode::Sum
    } else {
        group.pricing_mode.known()
    };
    match mode {
        GroupPricingMode::Unspecified | GroupPricingMode::Sum => Ok(sum),
        GroupPricingMode::Max => Ok(prices
            .iter()
            .copied()
            .max_by_key(|price| price.amount_minor)
            .unwrap_or(zero)),
        GroupPricingMode::AverageRoundUp => {
            let count = i64::try_from(prices.len()).map_err(|_overflow| MoneyError::Overflow)?;
            if count == 0 {
                return Ok(zero);
            }
            let mean = sum.amount_minor.div_euclid(count)
                + i64::from(sum.amount_minor.rem_euclid(count) != 0);
            Ok(Money::new(zero.currency_code, mean))
        }
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::ModifierGroupId;
    use pos_proto::menu::{
        GroupPricingMode, MenuCatalog, MenuEntry, MenuModifierAssignment, MenuModifierGroup,
        MenuOption,
    };
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::wire_enum::Open;
    use pos_proto::{DisplayName, MenuItemId, TaxClassId, Ulid};
    use proptest::prelude::*;

    use super::{ModifierSelectionError, check_modifier_selection, options_price};

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn group_id(n: u128) -> ModifierGroupId {
        ModifierGroupId::new(Ulid::from_u128(n))
    }

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    fn entry(n: u128, minor: i64, groups: &[u128]) -> MenuEntry {
        MenuEntry::new(
            item(n),
            DisplayName::new("item"),
            vnd(minor),
            TaxClassId::new(Ulid::from_u128(1)),
        )
        .with_modifier_groups(groups.iter().copied().map(group_id).collect())
    }

    fn option(n: u128, minor: i64, max_quantity: u16) -> MenuOption {
        MenuOption {
            menu_item_id: item(n),
            price: vnd(minor),
            preselected: false,
            max_quantity,
        }
    }

    /// A pizza (500) with a required single "Size" (700: 801, 802) and optional "Toppings" up to
    /// two (701: 810, 811, 812), both authored before options; a "Halves" item (600) of exactly
    /// two halves priced at the dearer (702: 820 at 150,000, 821 at 120,000); and a "Cheese"
    /// option (830) priced 20,000 up to twice (703) on the pizza only by its override.
    fn catalog() -> MenuCatalog {
        let size = MenuModifierGroup::new(
            group_id(700),
            DisplayName::new("Size"),
            (1, 1),
            vec![item(801), item(802)],
        );
        let toppings = MenuModifierGroup::new(
            group_id(701),
            DisplayName::new("Toppings"),
            (0, 2),
            vec![item(810), item(811), item(812)],
        );
        let mut halves = MenuModifierGroup::new(
            group_id(702),
            DisplayName::new("Halves"),
            (2, 2),
            vec![item(820), item(821)],
        );
        halves.options = vec![option(820, 150_000, 2), option(821, 120_000, 2)];
        halves.pricing_mode = Open::from_known(GroupPricingMode::Max);
        let mut cheese = MenuModifierGroup::new(
            group_id(703),
            DisplayName::new("Cheese"),
            (0, 3),
            vec![item(830)],
        );
        cheese.options = vec![option(830, 10_000, 1)];
        let mut pizza = entry(500, 150_000, &[700, 701, 703]);
        pizza.modifier_assignments = vec![MenuModifierAssignment {
            modifier_group_id: group_id(703),
            min_select: 0,
            max_select: 3,
            option_overrides: vec![option(830, 20_000, 2)],
            allocation_weights: Vec::new(),
        }];
        let mut catalog = MenuCatalog::new().with(pizza).with(entry(600, 0, &[702]));
        for (n, minor) in [
            (801, 0),
            (802, 40_000),
            (810, 15_000),
            (811, 15_000),
            (812, 15_000),
        ] {
            catalog = catalog.with(entry(n, minor, &[]));
        }
        catalog
            .with_modifier_group(size)
            .with_modifier_group(toppings)
            .with_modifier_group(halves)
            .with_modifier_group(cheese)
    }

    #[test]
    fn a_group_counts_only_its_own_members_and_an_optional_one_may_be_empty() {
        let menu = catalog();
        assert_eq!(
            check_modifier_selection(&menu, item(500), &[item(801)]),
            Ok(())
        );
        assert_eq!(
            check_modifier_selection(&menu, item(500), &[item(801), item(810), item(811)]),
            Ok(()),
            "toppings neither satisfy nor break the size rule"
        );
        assert_eq!(
            check_modifier_selection(&menu, item(500), &[]),
            Err(ModifierSelectionError::GroupRuleBroken(group_id(700)))
        );
        assert_eq!(
            check_modifier_selection(&menu, item(500), &[item(801), item(802)]),
            Err(ModifierSelectionError::GroupRuleBroken(group_id(700)))
        );
        assert_eq!(
            check_modifier_selection(
                &menu,
                item(500),
                &[item(801), item(810), item(811), item(812)]
            ),
            Err(ModifierSelectionError::GroupRuleBroken(group_id(701)))
        );
    }

    #[test]
    fn an_option_takes_its_quantity_as_the_item_sets_it() {
        let menu = catalog();
        let twice = [item(801), item(830), item(830)];
        assert_eq!(
            check_modifier_selection(&menu, item(500), &twice),
            Ok(()),
            "the pizza's override allows two"
        );
        assert_eq!(
            check_modifier_selection(
                &menu,
                item(500),
                &[item(801), item(830), item(830), item(830)]
            ),
            Err(ModifierSelectionError::TooMany(item(830)))
        );
    }

    #[test]
    fn options_add_by_their_groups_pricing_mode_and_legacy_members_by_their_items() {
        let menu = catalog();
        let zero = vnd(0);
        // Half-and-half at the dearer half.
        assert_eq!(
            options_price(&menu, item(600), &[item(820), item(821)], zero),
            Ok((vnd(150_000), Vec::new()))
        );
        // The override's 20,000 per cheese, twice; the size is a legacy member.
        assert_eq!(
            options_price(&menu, item(500), &[item(802), item(830), item(830)], zero),
            Ok((vnd(40_000), vec![item(802)]))
        );
    }

    #[test]
    fn an_average_rounds_up_to_the_minor_unit() {
        let mut menu = catalog();
        let mut halves = menu
            .modifier_groups()
            .iter()
            .find(|group| group.modifier_group_id == group_id(702))
            .cloned()
            .expect("halves");
        halves.pricing_mode = Open::from_known(GroupPricingMode::AverageRoundUp);
        halves.options = vec![option(820, 100_001, 2), option(821, 100_000, 2)];
        menu = MenuCatalog::new()
            .with(entry(600, 0, &[702]))
            .with_modifier_group(halves);
        assert_eq!(
            options_price(&menu, item(600), &[item(820), item(821)], vnd(0)),
            Ok((vnd(100_001), Vec::new())),
            "200,001 / 2 rounds up"
        );
    }

    proptest! {
        /// Whatever the prices, `SUM` is their sum, `MAX` the dearest and `AVERAGE_ROUND_UP` lies
        /// between the cheapest and the dearest — in integer minor units.
        #[test]
        fn pricing_modes_keep_their_laws(prices in proptest::collection::vec(0_i64..1_000_000, 1..5)) {
            let ids: Vec<MenuItemId> = (0..prices.len()).map(|n| item(900 + n as u128)).collect();
            let options: Vec<MenuOption> = ids
                .iter()
                .zip(&prices)
                .map(|(id, minor)| MenuOption { menu_item_id: *id, price: vnd(*minor), preselected: false, max_quantity: 1 })
                .collect();
            let count = u16::try_from(ids.len()).unwrap_or(u16::MAX);
            for (mode, check) in [
                (GroupPricingMode::Sum, 0),
                (GroupPricingMode::Max, 1),
                (GroupPricingMode::AverageRoundUp, 2),
            ] {
                let mut group = MenuModifierGroup::new(group_id(1), DisplayName::new("g"), (0, count), ids.clone());
                group.options = options.clone();
                group.pricing_mode = Open::from_known(mode);
                let menu = MenuCatalog::new().with(entry(1, 0, &[1])).with_modifier_group(group);
                let (added, legacy) = options_price(&menu, item(1), &ids, vnd(0)).expect("priced");
                prop_assert!(legacy.is_empty());
                let (low, high) = (prices.iter().min().copied().unwrap_or(0), prices.iter().max().copied().unwrap_or(0));
                match check {
                    0 => prop_assert_eq!(added.amount_minor, prices.iter().sum::<i64>()),
                    1 => prop_assert_eq!(added.amount_minor, high),
                    _ => prop_assert!(added.amount_minor >= low && added.amount_minor <= high),
                }
            }
        }
    }
}
