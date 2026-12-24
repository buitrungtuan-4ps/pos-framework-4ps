// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A placement's prices on the channels a rule derives
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 2), worked out with `pos_core::menu::derive_channel_price`, and each price list's
//! ([ADR-0300](../../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
//! decision 3), with `pos_core::menu::price_on_list`.

use std::collections::BTreeMap;

use pos_core::menu::{derive_channel_price, price_on_list};
use pos_proto::enums::SalesChannel;
use pos_proto::ids::MenuItemId;
use pos_proto::menu::{MAX_PRICE_LISTS, PriceListCode};
use pos_proto::wire_enum::WireEnum;

use super::CompileError;
use crate::catalog::{ChannelPrice, MenuId, MenuPlacement, MenuPriceRule};

/// Each resolved placement with a price added for every channel a rule along `chain` derives and
/// the placement does not type. A typed price is the per-item override and wins; a rule whose base
/// channel the placement does not type derives nothing, so the item is not sold there, as before.
pub(super) fn with_derived_prices(
    chain: &[MenuId],
    resolved: &BTreeMap<MenuItemId, &MenuPlacement>,
    rules: &[MenuPriceRule],
) -> Result<BTreeMap<MenuItemId, MenuPlacement>, CompileError> {
    // The most specific menu's rule for each channel: `chain` runs from the menu itself upward.
    let mut by_channel: BTreeMap<&str, &MenuPriceRule> = BTreeMap::new();
    for menu_id in chain {
        for rule in rules
            .iter()
            .filter(|rule| rule.menu_id == *menu_id && rule.price_list_code.is_none())
        {
            if rule.sales_channel.is_unrecognised() || rule.base_sales_channel.is_unrecognised() {
                continue;
            }
            by_channel
                .entry(rule.sales_channel.known().as_wire())
                .or_insert(rule);
        }
    }
    let mut derived = BTreeMap::new();
    for (item_id, placement) in resolved {
        let original: &MenuPlacement = placement;
        let mut placement = original.clone();
        for (channel, rule) in &by_channel {
            // Only typed prices count, never one derived a moment ago: a rule's base is typed
            // (ADR-0292 decision 1, depth one).
            let typed = |token: &str| {
                original
                    .prices
                    .iter()
                    .find(|price| price.sales_channel.as_wire() == token)
                    .map(|price| price.unit_price)
            };
            if typed(channel).is_some() {
                continue;
            }
            let Some(base) = typed(rule.base_sales_channel.known().as_wire()) else {
                continue;
            };
            let unit_price = derive_channel_price(base, rule.derivation()).map_err(|_money| {
                CompileError::DerivedPrice {
                    menu_item_id: *item_id,
                    sales_channel: (*channel).to_owned(),
                }
            })?;
            placement.prices.push(ChannelPrice {
                sales_channel: rule.sales_channel.clone(),
                unit_price,
            });
        }
        derived.insert(*item_id, placement);
    }
    Ok(derived)
}

/// The most specific rule along `chain` for each (channel, price list), keyed by the channel's wire
/// token and the code: `chain` runs from the menu itself upward.
fn list_rules<'a>(
    chain: &[MenuId],
    rules: &'a [MenuPriceRule],
) -> BTreeMap<(&'static str, &'a PriceListCode), &'a MenuPriceRule> {
    let mut by_list = BTreeMap::new();
    for menu_id in chain {
        for rule in rules.iter().filter(|rule| rule.menu_id == *menu_id) {
            let Some(code) = &rule.price_list_code else {
                continue;
            };
            if rule.sales_channel.is_unrecognised() || rule.base_sales_channel.is_unrecognised() {
                continue;
            }
            by_list
                .entry((rule.sales_channel.known().as_wire(), code))
                .or_insert(rule);
        }
    }
    by_list
}

/// One price list's placements: the list's channel, its code, and each item the channel sells with
/// that one price, the list's.
type ListPlacements = (
    SalesChannel,
    PriceListCode,
    BTreeMap<MenuItemId, MenuPlacement>,
);

/// For each price list a rule along `chain` names, the placements its catalog compiles from: each
/// item `derived` sells on the list's channel, priced by `price_on_list` from its channel price and
/// the list's most specific rule on its **typed** base price. In channel then code order.
pub(super) fn price_list_placements(
    chain: &[MenuId],
    typed: &BTreeMap<MenuItemId, &MenuPlacement>,
    derived: &BTreeMap<MenuItemId, MenuPlacement>,
    rules: &[MenuPriceRule],
) -> Result<Vec<ListPlacements>, CompileError> {
    let by_list = list_rules(chain, rules);
    if by_list.len() > MAX_PRICE_LISTS {
        return Err(CompileError::TooManyPriceLists(by_list.len()));
    }
    let mut lists = Vec::with_capacity(by_list.len());
    for ((token, code), rule) in by_list {
        let channel = rule.sales_channel.known();
        let mut placements = BTreeMap::new();
        for (item_id, placement) in derived {
            let price_on = |wanted: &str| {
                placement
                    .prices
                    .iter()
                    .find(|price| price.sales_channel.as_wire() == wanted)
            };
            let channel_price = price_on(token);
            // Only a typed price is a base, never one a rule derived (depth one).
            let typed_base = typed.get(item_id).and_then(|original| {
                original
                    .prices
                    .iter()
                    .find(|price| price.sales_channel == rule.base_sales_channel)
            });
            let Some(unit_price) = price_on_list(
                channel_price.map(|price| price.unit_price),
                None,
                typed_base.map(|base| (base.unit_price, rule.derivation())),
            )
            .map_err(|_money| CompileError::DerivedPrice {
                menu_item_id: *item_id,
                sales_channel: format!("{token}/{code}"),
            })?
            else {
                continue;
            };
            let mut listed = placement.clone();
            listed.prices = vec![ChannelPrice {
                sales_channel: rule.sales_channel.clone(),
                unit_price,
            }];
            placements.insert(*item_id, listed);
        }
        lists.push((channel, code.clone(), placements));
    }
    Ok(lists)
}
