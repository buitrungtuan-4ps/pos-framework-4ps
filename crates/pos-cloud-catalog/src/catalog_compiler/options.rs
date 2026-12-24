// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One channel's modifier groups as the compiled book carries them
//! ([ADR-0127](../../../../docs/adr/0127-modifier-groups-reach-the-edge.md),
//! [ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)).
//!
//! Each option's price is resolved here for the channel with `pos_core::menu::option_price`, so the
//! store adds published numbers and never re-derives a rule. A group authored before ADR-0291 — no
//! option rows, default pricing mode, not split, not kitchen-only — compiles exactly as it did:
//! members priced as their own items, no `options`, no assignment on any entry.

use std::collections::{BTreeMap, BTreeSet};

use pos_core::menu::{OptionPricing, option_price};
use pos_proto::ids::{CourseId, MenuItemId, ModifierGroupId};
use pos_proto::menu::{
    GroupPricingMode, ItemKind, MenuAllocationWeight, MenuModifierAssignment, MenuOption,
    OptionPriceMode,
};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::{MenuEntry, MenuModifierGroup};

use super::{CompileError, compiled_entry};
use crate::catalog::{CatalogItem, Course, GroupOption, ModifierGroup, OptionOverride};
use crate::registry::EntityStatus;

/// What the channel pass reads about the tenant beyond the channel's own entries.
pub(super) struct GroupContext<'a> {
    /// The active groups by id.
    pub(super) group_by_id: &'a BTreeMap<ModifierGroupId, &'a ModifierGroup>,
    /// Item → the active groups attached to it, by (sort, id).
    pub(super) groups_by_item: &'a BTreeMap<MenuItemId, BTreeSet<(i32, ModifierGroupId)>>,
    /// Every catalog item, for an option offered on a channel that does not price it.
    pub(super) item_by_id: &'a BTreeMap<MenuItemId, &'a CatalogItem>,
    /// The active courses.
    pub(super) course_by_id: &'a BTreeMap<CourseId, &'a Course>,
}

/// Whether a group carries any ADR-0291 data, and so publishes `options`.
fn linked(group: &ModifierGroup) -> bool {
    !group.options.is_empty()
        || group.pricing_mode.known() != GroupPricingMode::Unspecified
        || group.pricing_mode.is_unrecognised()
        || group.split
        || group.kitchen_only
}

/// How an option is priced, with `overridden`'s fields where it sets them.
fn pricing_of(option: &GroupOption, overridden: Option<&OptionOverride>) -> OptionPricing {
    let mode = overridden
        .and_then(|over| over.price_mode.as_ref())
        .unwrap_or(&option.price_mode)
        .known();
    OptionPricing {
        mode,
        amount: overridden
            .and_then(|over| over.price_amount)
            .or(option.price_amount),
        bps: overridden
            .and_then(|over| over.price_bps)
            .or(option.price_bps),
    }
}

/// The options of `group` this channel can offer, in display order, each with its price; `priced`
/// is the channel's price of each item it sells.
fn offered_options(
    group: &ModifierGroup,
    priced: &BTreeMap<MenuItemId, Money>,
    currency: CurrencyCode,
) -> Result<Vec<MenuOption>, CompileError> {
    let mut options = group.effective_options();
    options.sort_by_key(|option| (option.sort, option.menu_item_id));
    let mut offered = Vec::with_capacity(options.len());
    for option in &options {
        let price = option_price(
            pricing_of(option, None),
            priced.get(&option.menu_item_id).copied(),
            currency,
        )
        .map_err(|_money| CompileError::OptionPrice {
            modifier_group_id: group.modifier_group_id,
            menu_item_id: option.menu_item_id,
        })?;
        if let Some(price) = price {
            offered.push(MenuOption {
                menu_item_id: option.menu_item_id,
                price,
                preselected: option.preselected,
                max_quantity: option.max_quantity,
            });
        }
    }
    Ok(offered)
}

/// One channel's publishable modifier groups, with the ids of the ones it cannot offer stripped from
/// `entries`, an entry added for each option it offers at its own price but does not sell alone,
/// and each entry's own rules where they differ from its groups'.
///
/// Dropped on the way down, per channel, because a group is a rule about what this channel sells:
/// an **archived** group; an option this channel cannot price (a member it does not sell, priced
/// from its item); and a group left with no option, or fewer than `min_select`.
pub(super) fn publishable_groups(
    entries: &mut Vec<MenuEntry>,
    context: &GroupContext<'_>,
) -> Result<Vec<MenuModifierGroup>, CompileError> {
    let Some(currency) = entries.first().map(|entry| entry.unit_price.currency_code) else {
        return Ok(Vec::new());
    };
    let priced: BTreeMap<MenuItemId, Money> = entries
        .iter()
        .map(|entry| (entry.menu_item_id, entry.unit_price))
        .collect();
    let mut offered_by_group: BTreeMap<ModifierGroupId, Vec<MenuOption>> = BTreeMap::new();
    // An option a channel offers without selling it alone needs an entry, and that entry may attach
    // groups of its own: walk until nothing new appears. Each round reaches one level deeper, and the
    // write refuses nesting past `MAX_OPTION_DEPTH`, so this ends; the bound is a backstop.
    for _round in 0..=crate::catalog::option_rules::MAX_OPTION_DEPTH {
        let attached: BTreeSet<ModifierGroupId> = entries
            .iter()
            .flat_map(|entry| entry.modifier_group_ids.iter().copied())
            .collect();
        let mut extra: BTreeSet<MenuItemId> = BTreeSet::new();
        for group_id in attached {
            if offered_by_group.contains_key(&group_id) {
                continue;
            }
            let Some(group) = context.group_by_id.get(&group_id) else {
                continue;
            };
            let offered = offered_options(group, &priced, currency)?;
            extra.extend(
                offered
                    .iter()
                    .map(|option| option.menu_item_id)
                    .filter(|id| !priced.contains_key(id)),
            );
            offered_by_group.insert(group_id, offered);
        }
        let known: BTreeSet<MenuItemId> = entries.iter().map(|entry| entry.menu_item_id).collect();
        let added = add_option_entries(entries, &extra, &known, currency, context);
        if !added {
            break;
        }
    }
    entries.sort_by_key(|entry| entry.menu_item_id);

    let mut published = Vec::new();
    for (group_id, offered) in &offered_by_group {
        let Some(group) = context.group_by_id.get(group_id) else {
            continue;
        };
        let offerable = u16::try_from(offered.len()).unwrap_or(u16::MAX);
        if offered.is_empty() || offerable < group.min_select {
            continue;
        }
        published.push(proto_group(group, offered));
    }
    let carried: BTreeSet<ModifierGroupId> = published
        .iter()
        .map(|group| group.modifier_group_id)
        .collect();
    for entry in entries.iter_mut() {
        entry.modifier_group_ids.retain(|id| carried.contains(id));
        entry.modifier_assignments = assignments_for(entry, context, &priced, &offered_by_group)?;
    }
    Ok(published)
}

/// Adds an entry, sold only as an option, for each id in `extra` the channel does not already
/// carry; whether any was added.
fn add_option_entries(
    entries: &mut Vec<MenuEntry>,
    extra: &BTreeSet<MenuItemId>,
    known: &BTreeSet<MenuItemId>,
    currency: CurrencyCode,
    context: &GroupContext<'_>,
) -> bool {
    let mut added = false;
    for id in extra.difference(known) {
        let Some(item) = context
            .item_by_id
            .get(id)
            .filter(|item| item.status != EntityStatus::Archived)
        else {
            continue;
        };
        let mut entry = compiled_entry(
            item,
            Money::zero(currency),
            true,
            context.groups_by_item.get(id),
            context.course_by_id,
        );
        entry.standalone = false;
        entries.push(entry);
        added = true;
    }
    added
}

/// The wire group: members in display order, and `options` when it carries ADR-0291 data.
fn proto_group(group: &ModifierGroup, offered: &[MenuOption]) -> MenuModifierGroup {
    let mut proto = MenuModifierGroup::new(
        group.modifier_group_id,
        DisplayName::new(group.name.as_str()),
        (group.min_select, group.max_select),
        offered.iter().map(|option| option.menu_item_id).collect(),
    );
    proto.display_name_translations = group
        .name_translations
        .iter()
        .map(|(locale, name)| (locale.clone(), DisplayName::new(name.as_str())))
        .collect();
    if linked(group) {
        proto.options = offered.to_vec();
        proto.pricing_mode = group.pricing_mode.clone();
        proto.split = group.split;
        proto.kitchen_only = group.kitchen_only;
    }
    proto
}

/// `entry`'s own rules for the groups it carries, where they differ from the group's, in the
/// order its ids name them. A combo carries one for every slot: under a combo an option whose price
/// mode is unspecified is free (ADR-0291 decision 4), and each option the channel offers carries its
/// allocation weight (ADR-0295 decision 4).
fn assignments_for(
    entry: &MenuEntry,
    context: &GroupContext<'_>,
    priced: &BTreeMap<MenuItemId, Money>,
    offered_by_group: &BTreeMap<ModifierGroupId, Vec<MenuOption>>,
) -> Result<Vec<MenuModifierAssignment>, CompileError> {
    let combo = entry.kind.known() == ItemKind::Combo;
    let currency = entry.unit_price.currency_code;
    let mut assignments = Vec::new();
    for group_id in &entry.modifier_group_ids {
        let Some(group) = context.group_by_id.get(group_id) else {
            continue;
        };
        let assignment = group
            .assignments
            .iter()
            .find(|assignment| assignment.menu_item_id == entry.menu_item_id);
        let overrides = assignment.map_or(&[][..], |found| found.option_overrides.as_slice());
        let plain = assignment.is_none_or(|found| {
            found.min_select.is_none() && found.max_select.is_none() && overrides.is_empty()
        });
        if plain && !combo {
            continue;
        }
        let mut option_overrides = Vec::new();
        for option in group.effective_options() {
            let overridden = overrides
                .iter()
                .find(|over| over.menu_item_id == option.menu_item_id);
            let mut pricing = pricing_of(&option, overridden);
            let free = combo && pricing.mode == OptionPriceMode::Unspecified;
            if overridden.is_none() && !free {
                continue;
            }
            if free {
                pricing.mode = OptionPriceMode::Free;
            }
            let price = option_price(pricing, priced.get(&option.menu_item_id).copied(), currency)
                .map_err(|_money| CompileError::OptionPrice {
                    modifier_group_id: group.modifier_group_id,
                    menu_item_id: option.menu_item_id,
                })?;
            if let Some(price) = price {
                option_overrides.push(MenuOption {
                    menu_item_id: option.menu_item_id,
                    price,
                    preselected: overridden
                        .and_then(|over| over.preselected)
                        .unwrap_or(option.preselected),
                    max_quantity: option.max_quantity,
                });
            }
        }
        let allocation_weights = if combo {
            let offered = offered_by_group
                .get(group_id)
                .map_or(&[][..], Vec::as_slice);
            refuse_negative_slot_option(entry, *group_id, offered, &option_overrides)?;
            allocation_weights(entry, group, offered, priced)?
        } else {
            Vec::new()
        };
        assignments.push(MenuModifierAssignment {
            modifier_group_id: *group_id,
            min_select: assignment
                .and_then(|found| found.min_select)
                .unwrap_or(group.min_select),
            max_select: assignment
                .and_then(|found| found.max_select)
                .unwrap_or(group.max_select),
            option_overrides,
            allocation_weights,
        });
    }
    Ok(assignments)
}

/// Refuses a combo's slot whose option the combo would sell below zero: its price on this combo
/// (the combo's own override, else the group's published price) is the component's extras, which
/// the split takes off the combo's price and which may not be negative (`pos_core::menu::combo_shares`).
///
/// # Errors
///
/// [`CompileError::ComboNegativeOption`] naming the combo, the slot and the option; the channel is
/// filled in by the caller.
fn refuse_negative_slot_option(
    combo: &MenuEntry,
    modifier_group_id: ModifierGroupId,
    offered: &[MenuOption],
    on_combo: &[MenuOption],
) -> Result<(), CompileError> {
    let below_zero = offered.iter().find_map(|option| {
        let price = on_combo
            .iter()
            .find(|own| own.menu_item_id == option.menu_item_id)
            .map_or(option.price, |own| own.price);
        (price.amount_minor < 0).then_some(option.menu_item_id)
    });
    below_zero.map_or(Ok(()), |menu_item_id| {
        Err(CompileError::ComboNegativeOption {
            combo_id: combo.menu_item_id,
            modifier_group_id,
            menu_item_id,
            sales_channel: String::new(),
        })
    })
}

/// What one of each option the channel offers in a combo's slot weighs: its item's standalone price
/// on the channel, else its authored `allocation_price` (ADR-0295 decision 4).
///
/// # Errors
///
/// [`CompileError::ComboWithoutWeight`] for an option with neither; the channel is filled in by
/// the caller.
fn allocation_weights(
    combo: &MenuEntry,
    group: &ModifierGroup,
    offered: &[MenuOption],
    priced: &BTreeMap<MenuItemId, Money>,
) -> Result<Vec<MenuAllocationWeight>, CompileError> {
    let currency = combo.unit_price.currency_code;
    let authored: BTreeMap<MenuItemId, i64> = group
        .effective_options()
        .iter()
        .filter_map(|option| Some((option.menu_item_id, option.allocation_price?)))
        .collect();
    offered
        .iter()
        .map(|option| {
            let standalone = priced
                .get(&option.menu_item_id)
                .copied()
                .filter(|price| price.amount_minor > 0);
            let weight = standalone.or_else(|| {
                authored
                    .get(&option.menu_item_id)
                    .filter(|amount| **amount > 0)
                    .map(|amount| Money::new(currency, *amount))
            });
            weight
                .map(|allocation_weight| MenuAllocationWeight {
                    menu_item_id: option.menu_item_id,
                    allocation_weight,
                })
                .ok_or_else(|| CompileError::ComboWithoutWeight {
                    combo_id: combo.menu_item_id,
                    modifier_group_id: group.modifier_group_id,
                    menu_item_id: option.menu_item_id,
                    sales_channel: String::new(),
                })
        })
        .collect()
}
