// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A table's line priced by the edge
//! ([ADR-0290](../../../../../docs/adr/0290-the-edge-prices-a-tables-line-as-it-prices-every-other.md)):
//! from the session's menu, tax table and channel, as the counter path prices one (ADR-0146). The
//! device's amounts, name and tax rate are not trusted. The one thing read from them is an
//! open-price item's typed price
//! ([ADR-0222](../../../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
//! decision 4): the device's unit price less its modifiers', which must lie within the item's
//! bounds with `sales.line.add` alone. Any other price is a price override (ADR-0219).

use pos_core::menu::{RequestedChoice, RequestedLine, price_choices, reprice_line};
use pos_proto::menu::ModifierChoice;
use pos_proto::money::Money;

use crate::app::{AppError, EdgeSession, LineDraft};

/// `draft` priced by the edge from the session's book: the unit price, the line total, the item's
/// name, its tax class and the rate for that class on the session's channel, with `choices`, the
/// options asked for as a tree, as the line records them (ADR-0291 decision 10). An open-price
/// item's typed price is the device's unit price less its modifiers', and must lie within the
/// item's bounds.
///
/// # Errors
///
/// [`AppError::Domain`] with `PRICE_OUT_OF_RANGE` for a typed price outside the bounds, or with
/// `TAX_RATE_NOT_CONFIGURED`, [`AppError::ItemNotSellable`] for an item or modifier the book
/// cannot price, and [`AppError::ModifierSelectionInvalid`] for choices that break a group's rule
/// or that a store with no menu cannot price: the repricing's own refusals.
pub(in crate::app) fn priced_table_line(
    session: &EdgeSession,
    mut draft: LineDraft,
    choices: &[RequestedChoice],
) -> Result<(LineDraft, Vec<ModifierChoice>), AppError> {
    // A store that has synced no menu has nothing to price from, and its till shows nothing to sell
    // (it reads the same menu). The line is recorded as sent, as before ADR-0290 (decision 6); but
    // choices name groups, which only a menu holds.
    if session.menu.is_empty() {
        if !choices.is_empty() {
            return Err(AppError::ModifierSelectionInvalid);
        }
        return Ok((draft, Vec::new()));
    }
    let open = session
        .menu
        .get(draft.menu_item_id)
        .is_some_and(|entry| entry.codes.open_price.is_some());
    let typed_unit_price = if open && !choices.is_empty() {
        let zero = Money::zero(draft.unit_price.currency_code);
        let options = price_choices(&session.menu, draft.menu_item_id, choices, zero)
            .map_err(AppError::from_reprice)?;
        Some(
            draft
                .unit_price
                .checked_sub(options.total)
                .map_err(|error| AppError::Domain(error.into()))?,
        )
    } else if open {
        let mut typed = draft.unit_price;
        for modifier in draft
            .modifier_menu_item_ids
            .iter()
            .filter_map(|id| session.menu.get(*id))
        {
            typed = typed
                .checked_sub(modifier.unit_price)
                .map_err(|error| AppError::Domain(error.into()))?;
        }
        Some(typed)
    } else {
        None
    };
    let requested = RequestedLine {
        menu_item_id: draft.menu_item_id,
        quantity: draft.quantity,
        modifier_menu_item_ids: draft.modifier_menu_item_ids.clone(),
        quoted_unit_price: None,
        typed_unit_price,
        weight_source: None,
        modifier_choices: choices.to_vec(),
    };
    let priced = reprice_line(
        &session.menu,
        &session.tax_rates,
        session.sales_channel,
        &requested,
    )
    .map_err(AppError::from_reprice)?;
    draft.display_name = priced.display_name;
    draft.unit_price = priced.unit_price;
    draft.line_total = priced.line_total;
    draft.tax_class_id = priced.tax_class_id;
    draft.tax_rate = priced.tax_rate;
    draft.modifier_menu_item_ids = priced.modifier_menu_item_ids;
    Ok((draft, priced.modifier_choices))
}
