// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A placement's prices on the channels a rule derives
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 2), worked out with `pos_core::menu::derive_channel_price`.

use std::collections::BTreeMap;

use pos_core::menu::derive_channel_price;
use pos_proto::ids::MenuItemId;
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
        for rule in rules.iter().filter(|rule| rule.menu_id == *menu_id) {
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
