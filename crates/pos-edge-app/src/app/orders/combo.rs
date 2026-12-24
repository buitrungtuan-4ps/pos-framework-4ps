// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A combo line records its components' shares, the tax mode applied and what the bill taxes
//! ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decision 7), on every path a line is added by.

use pos_core::menu::{ComboPricing, combo_line};
use pos_proto::SalesChannel;
use pos_proto::events::SalesOrderLineAdded;
use pos_proto::ids::VendorId;
use pos_proto::wire_enum::Open;

use crate::app::{AppError, EdgeSession};

/// Fills `added`'s combo fields when its item is a combo on `channel`'s book; leaves every other
/// line exactly as it was.
///
/// # Errors
///
/// [`AppError::ModifierSelectionInvalid`] when the combo cannot be split: a component its slot
/// publishes no weight for, or one the book does not carry. The cloud refuses to publish such a
/// menu, so this guards a book from an older cloud.
pub(in crate::app) fn record_combo(
    session: &EdgeSession,
    channel: SalesChannel,
    vendor_id: Option<VendorId>,
    added: &mut SalesOrderLineAdded,
) -> Result<(), AppError> {
    // The book the line was priced from: a vendor's price list's prices weigh its combo's parts
    // (ADR-0300 decision 4).
    let menu = session.menu_for_order(channel, vendor_id);
    let Some(entry) = menu.get(added.menu_item_id) else {
        return Ok(());
    };
    let pricing = ComboPricing {
        menu,
        rates: &session.tax_rates,
        sales_channel: channel,
        store_mode: session.combo_tax_mode,
    };
    let combo = combo_line(
        entry,
        &added.modifier_choices,
        added.quantity,
        added.line_total,
        pricing,
    )
    .map_err(|_refused| AppError::ModifierSelectionInvalid)?;
    if let Some(combo) = combo {
        added.combo_tax_mode = Open::from_known(combo.combo_tax_mode);
        added.component_shares = combo.component_shares;
        added.tax_parts = combo.tax_parts;
    }
    Ok(())
}
