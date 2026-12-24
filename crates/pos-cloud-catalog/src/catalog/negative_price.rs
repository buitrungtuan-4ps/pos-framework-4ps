// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which of a modifier group's option prices take money off, and whether a write adds or changes
//! one ([ADR-0301](../../../../docs/adr/0301-an-option-price-that-takes-money-off-needs-its-own-permission.md)).
//! Pure: the route asks, and checks the permission when the answer is yes.

use std::collections::BTreeMap;

use pos_proto::ids::MenuItemId;
use pos_proto::menu::OptionPriceMode;
use pos_proto::wire_enum::Open;

use super::ModifierGroup;

/// Where a figure is authored: on the option itself (`None`), or on one assigned item's override of
/// it (`Some(item)`), then the option's item.
type Place = (Option<MenuItemId>, MenuItemId);

/// A figure that takes money off: a negative `ITEM_PLUS_AMOUNT` amount or `ITEM_PLUS_PERCENT` share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NegativeFigure {
    /// Minor units below zero.
    Amount(i64),
    /// Basis points below zero.
    Percent(i32),
}

/// The negative figure `mode` and its fields make, or `None`.
fn negative(
    mode: &Open<OptionPriceMode>,
    amount: Option<i64>,
    bps: Option<i32>,
) -> Option<NegativeFigure> {
    match mode.known() {
        OptionPriceMode::ItemPlusAmount => amount
            .filter(|value| *value < 0)
            .map(NegativeFigure::Amount),
        OptionPriceMode::ItemPlusPercent => {
            bps.filter(|value| *value < 0).map(NegativeFigure::Percent)
        }
        _ => None,
    }
}

/// Every negative figure of `group`, by where it is authored. An override's figure is read against
/// its own mode, else its option's.
fn negative_figures(group: &ModifierGroup) -> BTreeMap<Place, NegativeFigure> {
    let inherit = Open::from_known(OptionPriceMode::Unspecified);
    let mut figures = BTreeMap::new();
    for option in &group.options {
        if let Some(figure) = negative(&option.price_mode, option.price_amount, option.price_bps) {
            figures.insert((None, option.menu_item_id), figure);
        }
    }
    for assignment in &group.assignments {
        for overridden in &assignment.option_overrides {
            let own = group
                .options
                .iter()
                .find(|option| option.menu_item_id == overridden.menu_item_id)
                .map_or(&inherit, |option| &option.price_mode);
            let mode = overridden.price_mode.as_ref().unwrap_or(own);
            if let Some(figure) = negative(mode, overridden.price_amount, overridden.price_bps) {
                figures.insert(
                    (Some(assignment.menu_item_id), overridden.menu_item_id),
                    figure,
                );
            }
        }
    }
    figures
}

/// Whether storing `record` over `stored` (`None` for a new group) adds or changes a figure that
/// takes money off. A figure stored at the same place with the same value is kept, not set; removing
/// one, or raising it to zero or more, sets nothing.
#[must_use]
pub fn sets_negative_price(stored: Option<&ModifierGroup>, record: &ModifierGroup) -> bool {
    let kept = stored.map(negative_figures).unwrap_or_default();
    negative_figures(record)
        .iter()
        .any(|(place, figure)| kept.get(place) != Some(figure))
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::{MenuItemId, ModifierGroupId, TenantId};
    use pos_proto::menu::OptionPriceMode;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::sets_negative_price;
    use crate::catalog::{GroupAssignment, GroupOption, ModifierGroup, OptionOverride};
    use crate::registry::EntityStatus;

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn option(
        n: u128,
        mode: OptionPriceMode,
        amount: Option<i64>,
        bps: Option<i32>,
    ) -> GroupOption {
        let mut option = GroupOption::inherit(item(n), 0);
        option.price_mode = Open::from_known(mode);
        option.price_amount = amount;
        option.price_bps = bps;
        option
    }

    /// "Cheese" on pizza 500: "No cheese" (601) at item + `amount`, "Extra" (602) at a fixed 20,000.
    fn cheese(amount: i64) -> ModifierGroup {
        let mut group = ModifierGroup::legacy(
            ModifierGroupId::new(Ulid::from_u128(9)),
            TenantId::new(Ulid::from_u128(1)),
            "Cheese".to_owned(),
            (0, 1),
            Vec::new(),
            Vec::new(),
            EntityStatus::Active,
        );
        group.options = vec![
            option(601, OptionPriceMode::ItemPlusAmount, Some(amount), None),
            option(602, OptionPriceMode::Fixed, Some(20_000), None),
        ];
        group.assignments = vec![GroupAssignment::plain(item(500), 0)];
        group
    }

    #[test]
    fn a_new_group_with_a_price_that_takes_money_off_sets_one() {
        assert!(sets_negative_price(None, &cheese(-10_000)));
        assert!(!sets_negative_price(None, &cheese(0)));
        let mut percent = cheese(0);
        percent.options = vec![option(
            601,
            OptionPriceMode::ItemPlusPercent,
            None,
            Some(-1_000),
        )];
        assert!(sets_negative_price(None, &percent));
    }

    #[test]
    fn a_stored_figure_kept_as_it_is_sets_nothing_whatever_else_changes() {
        let stored = cheese(-10_000);
        let mut edited = stored.clone();
        edited.name = "Cheese choices".to_owned();
        edited.options.reverse();
        if let Some(extra) = edited.options.first_mut() {
            extra.price_amount = Some(25_000);
            extra.preselected = true;
        }
        edited.status = EntityStatus::Archived;
        assert!(!sets_negative_price(Some(&stored), &edited));
    }

    #[test]
    fn changing_a_stored_figure_sets_one_and_removing_or_raising_it_does_not() {
        let stored = cheese(-10_000);
        assert!(sets_negative_price(Some(&stored), &cheese(-5_000)));
        assert!(!sets_negative_price(Some(&stored), &cheese(5_000)));
        let mut removed = stored.clone();
        removed.options.remove(0);
        assert!(!sets_negative_price(Some(&stored), &removed));
    }

    #[test]
    fn an_override_is_read_against_its_option_mode_and_its_own_place() {
        let stored = cheese(0);
        let mut overridden = stored.clone();
        let mut on_pizza = GroupAssignment::plain(item(500), 0);
        on_pizza.option_overrides = vec![OptionOverride {
            menu_item_id: item(601),
            price_mode: None,
            price_amount: Some(-8_000),
            price_bps: None,
            preselected: None,
        }];
        overridden.assignments = vec![on_pizza];
        assert!(sets_negative_price(Some(&stored), &overridden));
        // The same figure on the option is not the override's: each place is its own.
        let moved = cheese(-8_000);
        assert!(sets_negative_price(Some(&moved), &overridden));
        assert!(!sets_negative_price(Some(&overridden), &overridden));
    }
}
