// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A combo line records its components' shares, the tax mode applied and what the bill taxes
//! ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decision 7), on every path a line is added by.

use pos_core::menu::{ComboPricing, combo_line};
use pos_proto::SalesChannel;
use pos_proto::events::SalesOrderLineAdded;
use pos_proto::menu::{MenuCatalog, PriceListCode};
use pos_proto::wire_enum::Open;

use crate::app::{AppError, EdgeSession};

/// What priced a line, decided once on one session snapshot: the snapshot, the catalogue it priced
/// from, the channel it taxed at and the price list it records
/// ([ADR-0302](../../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
/// decision 4).
///
/// The combo split is recorded from this, never from a session read again: a config pull between
/// pricing a line and recording it could otherwise weigh the components on a book that did not
/// price it, and the shares would not be the price's.
pub(in crate::app) struct PricedBy<'a> {
    /// The snapshot that priced the line: its tax rates and the store's combo mode.
    pub session: &'a EdgeSession,
    /// The catalogue the line was priced from.
    pub menu: &'a MenuCatalog,
    /// The channel the line was taxed at.
    pub channel: SalesChannel,
    /// The price list that priced it; `None` for the channel's own prices.
    pub price_list_code: Option<PriceListCode>,
}

/// Fills `added`'s combo fields when its item is a combo on the book that priced it; leaves every
/// other line exactly as it was.
///
/// # Errors
///
/// [`AppError::ModifierSelectionInvalid`] when the combo cannot be split: a component its slot
/// publishes no weight for, or one the book does not carry. The cloud refuses to publish such a
/// menu, so this guards a book from an older cloud.
pub(in crate::app) fn record_combo(
    priced_by: &PricedBy<'_>,
    added: &mut SalesOrderLineAdded,
) -> Result<(), AppError> {
    let menu = priced_by.menu;
    let Some(entry) = menu.get(added.menu_item_id) else {
        return Ok(());
    };
    let pricing = ComboPricing {
        menu,
        rates: &priced_by.session.tax_rates,
        sales_channel: priced_by.channel,
        store_mode: priced_by.session.combo_tax_mode,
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
