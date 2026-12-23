// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a modifier group's options and assignments must satisfy before they are stored
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decisions 3–5). Pure: the route lists the tenant's groups and asks.

use std::collections::{BTreeMap, BTreeSet};

use pos_proto::ids::MenuItemId;
use pos_proto::menu::OptionPriceMode;
use pos_proto::wire_enum::Open;

use super::{ModifierGroup, OptionOverride};
use crate::registry::EntityStatus;

/// The longest chain of items an option may nest to: item → option → option's option. The edge
/// holds a line's choices to the same bound.
pub const MAX_OPTION_DEPTH: usize = pos_core::menu::MAX_OPTION_DEPTH;

/// The most of one option a line may take.
pub const MAX_OPTION_QUANTITY: u16 = 99;

/// The largest share `ITEM_PLUS_PERCENT` may add or take, in basis points (±1000 %).
pub const MAX_PRICE_BPS: i32 = 100_000;

/// Why a price mode and its amount fields disagree, or `None` when they fit.
fn price_fields_violation(
    mode: &Open<OptionPriceMode>,
    amount: Option<i64>,
    bps: Option<i32>,
) -> Option<&'static str> {
    if mode.is_unrecognised() {
        return Some("is not a known OPTION_PRICE_MODE");
    }
    match mode.known() {
        OptionPriceMode::Unspecified | OptionPriceMode::Inherit | OptionPriceMode::Free => {
            (amount.is_some() || bps.is_some())
                .then_some("takes neither price_amount nor price_bps")
        }
        OptionPriceMode::Fixed => match (amount, bps) {
            (Some(value), None) if value >= 0 => None,
            (Some(_), None) => Some("FIXED takes a price_amount of zero or more"),
            _ => Some("FIXED takes a price_amount and no price_bps"),
        },
        OptionPriceMode::ItemPlusAmount => (amount.is_none() || bps.is_some())
            .then_some("ITEM_PLUS_AMOUNT takes a price_amount and no price_bps"),
        OptionPriceMode::ItemPlusPercent => match (amount, bps) {
            (None, Some(value)) if value.abs() <= MAX_PRICE_BPS => None,
            (None, Some(_)) => Some("ITEM_PLUS_PERCENT takes price_bps within ±100000"),
            _ => Some("ITEM_PLUS_PERCENT takes a price_bps and no price_amount"),
        },
    }
}

/// An override's price fields against the mode it ends up with (its own, or the option's).
fn override_violation(
    overridden: &OptionOverride,
    own_mode: &Open<OptionPriceMode>,
) -> Option<&'static str> {
    if overridden.price_mode.is_none()
        && overridden.price_amount.is_none()
        && overridden.price_bps.is_none()
    {
        return None;
    }
    let mode = overridden.price_mode.as_ref().unwrap_or(own_mode);
    price_fields_violation(mode, overridden.price_amount, overridden.price_bps)
}

/// Every reason `group`'s options and assignments cannot be stored, each naming its field.
#[must_use]
pub fn option_violations(group: &ModifierGroup) -> Vec<String> {
    let mut violations = Vec::new();
    let mut modes: BTreeMap<MenuItemId, &Open<OptionPriceMode>> = BTreeMap::new();
    for (index, option) in group.options.iter().enumerate() {
        if modes
            .insert(option.menu_item_id, &option.price_mode)
            .is_some()
        {
            violations.push(format!(
                "options[{index}].menu_item_id {} is offered twice",
                option.menu_item_id
            ));
        }
        if !(1..=MAX_OPTION_QUANTITY).contains(&option.max_quantity) {
            violations.push(format!(
                "options[{index}].max_quantity must be 1 to {MAX_OPTION_QUANTITY}"
            ));
        }
        if let Some(why) =
            price_fields_violation(&option.price_mode, option.price_amount, option.price_bps)
        {
            violations.push(format!("options[{index}].price_mode {why}"));
        }
        if option.allocation_price.is_some_and(|amount| amount <= 0) {
            violations.push(format!(
                "options[{index}].allocation_price must be above zero (ADR-0295)"
            ));
        }
    }
    let inherit = Open::from_known(OptionPriceMode::Unspecified);
    let mut attached = BTreeSet::new();
    for (index, assignment) in group.assignments.iter().enumerate() {
        if !attached.insert(assignment.menu_item_id) {
            violations.push(format!(
                "assignments[{index}].menu_item_id {} is attached twice",
                assignment.menu_item_id
            ));
        }
        let min = assignment.min_select.unwrap_or(group.min_select);
        let max = assignment.max_select.unwrap_or(group.max_select);
        if min > max {
            violations.push(format!(
                "assignments[{index}].min_select {min} is above max_select {max}"
            ));
        }
        for (inner, overridden) in assignment.option_overrides.iter().enumerate() {
            let field = format!("assignments[{index}].option_overrides[{inner}]");
            let own = if group.options.is_empty() {
                group
                    .member_item_ids
                    .contains(&overridden.menu_item_id)
                    .then_some(&inherit)
            } else {
                modes.get(&overridden.menu_item_id).copied()
            };
            let Some(own) = own else {
                violations.push(format!(
                    "{field}.menu_item_id {} is not an option of this group",
                    overridden.menu_item_id
                ));
                continue;
            };
            if let Some(why) = override_violation(overridden, own) {
                violations.push(format!("{field}.price_mode {why}"));
            }
        }
    }
    violations
}

/// Why storing `changed` beside the tenant's other `groups` would make an option nest into itself
/// or deeper than [`MAX_OPTION_DEPTH`], or `None` when it may be stored.
///
/// An item offers an option when an active group attached to it lists that option; the chain of
/// items so linked may not loop and may not hold more than [`MAX_OPTION_DEPTH`] items.
#[must_use]
pub fn nesting_violation(groups: &[ModifierGroup], changed: &ModifierGroup) -> Option<String> {
    let mut edges: BTreeMap<MenuItemId, BTreeSet<MenuItemId>> = BTreeMap::new();
    let current = groups
        .iter()
        .filter(|group| group.modifier_group_id != changed.modifier_group_id)
        .chain(core::iter::once(changed))
        .filter(|group| group.status != EntityStatus::Archived);
    for group in current {
        let options: Vec<MenuItemId> = group
            .effective_options()
            .iter()
            .map(|option| option.menu_item_id)
            .collect();
        for assignment in group.effective_assignments() {
            edges
                .entry(assignment.menu_item_id)
                .or_default()
                .extend(options.iter().copied());
        }
    }
    let mut depth: BTreeMap<MenuItemId, usize> = BTreeMap::new();
    let mut on_path = BTreeSet::new();
    let starts: Vec<MenuItemId> = edges.keys().copied().collect();
    for start in starts {
        if let Err(violation) = longest_chain(start, &edges, &mut depth, &mut on_path) {
            return Some(violation);
        }
    }
    depth
        .iter()
        .find(|(_, items)| **items > MAX_OPTION_DEPTH)
        .map(|(item, _)| {
            format!(
                "assignments: item {item} would nest options more than {MAX_OPTION_DEPTH} items deep"
            )
        })
}

/// The number of items in the longest chain from `item`, memoised in `depth`; an error on a loop.
fn longest_chain(
    item: MenuItemId,
    edges: &BTreeMap<MenuItemId, BTreeSet<MenuItemId>>,
    depth: &mut BTreeMap<MenuItemId, usize>,
    on_path: &mut BTreeSet<MenuItemId>,
) -> Result<usize, String> {
    if let Some(known) = depth.get(&item) {
        return Ok(*known);
    }
    if !on_path.insert(item) {
        return Err(format!(
            "options: item {item} would be offered as an option of itself"
        ));
    }
    let mut deepest = 0;
    if let Some(next) = edges.get(&item) {
        for option in next {
            deepest = deepest.max(longest_chain(*option, edges, depth, on_path)?);
        }
    }
    on_path.remove(&item);
    depth.insert(item, deepest + 1);
    Ok(deepest + 1)
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::{MenuItemId, ModifierGroupId, TenantId};
    use pos_proto::menu::OptionPriceMode;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::{MAX_OPTION_DEPTH, nesting_violation, option_violations};
    use crate::catalog::{GroupAssignment, GroupOption, ModifierGroup, OptionOverride};
    use crate::registry::EntityStatus;

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn group(id: u128, members: &[u128], attached: &[u128]) -> ModifierGroup {
        ModifierGroup::legacy(
            ModifierGroupId::new(Ulid::from_u128(id)),
            TenantId::new(Ulid::from_u128(1)),
            "Group".to_owned(),
            (0, 1),
            members.iter().copied().map(item).collect(),
            attached.iter().copied().map(item).collect(),
            EntityStatus::Active,
        )
    }

    fn priced(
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

    #[test]
    fn each_price_mode_takes_exactly_its_own_fields() {
        let mut sizes = group(9, &[], &[500]);
        sizes.options = vec![
            priced(601, OptionPriceMode::Inherit, None, None),
            priced(602, OptionPriceMode::Fixed, Some(20_000), None),
            priced(603, OptionPriceMode::ItemPlusAmount, Some(-5_000), None),
            priced(604, OptionPriceMode::ItemPlusPercent, None, Some(1_000)),
            priced(605, OptionPriceMode::Free, None, None),
        ];
        assert!(option_violations(&sizes).is_empty());

        sizes.options = vec![
            priced(601, OptionPriceMode::Free, Some(1), None),
            priced(602, OptionPriceMode::Fixed, Some(-1), None),
            priced(603, OptionPriceMode::ItemPlusAmount, None, None),
            priced(604, OptionPriceMode::ItemPlusPercent, None, Some(200_000)),
        ];
        let violations = option_violations(&sizes);
        assert_eq!(violations.len(), 4, "{violations:?}");
        assert!(
            violations
                .first()
                .is_some_and(|first| first.starts_with("options[0].price_mode"))
        );
    }

    #[test]
    fn an_allocation_price_must_be_above_zero() {
        let mut drinks = group(9, &[], &[800]);
        let mut coca = priced(701, OptionPriceMode::Free, None, None);
        coca.allocation_price = Some(50_000);
        drinks.options = vec![coca.clone()];
        assert!(option_violations(&drinks).is_empty());
        coca.allocation_price = Some(0);
        drinks.options = vec![coca];
        assert_eq!(
            option_violations(&drinks),
            vec!["options[0].allocation_price must be above zero (ADR-0295)".to_owned()]
        );
    }

    #[test]
    fn a_duplicate_option_a_zero_quantity_an_inverted_rule_and_a_stray_override_are_refused() {
        let mut sizes = group(9, &[], &[]);
        let mut none = GroupOption::inherit(item(601), 1);
        none.max_quantity = 0;
        sizes.options = vec![GroupOption::inherit(item(601), 0), none];
        let mut narrow = GroupAssignment::plain(item(500), 0);
        narrow.min_select = Some(2);
        narrow.option_overrides = vec![OptionOverride {
            menu_item_id: item(999),
            price_mode: None,
            price_amount: Some(1),
            price_bps: None,
            preselected: None,
        }];
        sizes.assignments = vec![narrow];
        let violations = option_violations(&sizes);
        assert_eq!(violations.len(), 4, "{violations:?}");
    }

    #[test]
    fn an_option_that_offers_its_own_item_is_a_loop() {
        // Coke (700) offers Ice (701); a group making Ice offer Coke closes the loop.
        let ice = group(1, &[701], &[700]);
        let back = group(2, &[700], &[701]);
        assert!(nesting_violation(&[ice], &back).is_some_and(|why| why.contains("itself")));
    }

    #[test]
    fn three_items_deep_is_allowed_and_four_is_refused() {
        // Combo (500) → Coke (700) → Ice (701): three items.
        let drinks = group(1, &[700], &[500]);
        let ice = group(2, &[701], &[700]);
        assert_eq!(nesting_violation(std::slice::from_ref(&drinks), &ice), None);
        // Ice → Lemon (702) makes four.
        let lemon = group(3, &[702], &[701]);
        let refused = nesting_violation(&[drinks, ice], &lemon);
        assert!(
            refused.is_some_and(|why| why.contains(&MAX_OPTION_DEPTH.to_string())),
            "a fourth level is refused"
        );
    }

    #[test]
    fn an_archived_group_does_not_count() {
        let ice = group(1, &[701], &[700]);
        let mut back = group(2, &[700], &[701]);
        back.status = EntityStatus::Archived;
        assert_eq!(nesting_violation(&[ice], &back), None);
    }
}
