// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A line priced in the cloud as the store would price it
//! ([ADR-0292](../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4): the console's previews ask here instead of keeping their own copy of the arithmetic.
//!
//! Nothing here is a second pricing implementation. The line is priced by
//! [`pos_core::menu::reprice_line`], the function every way an order comes in at the store prices
//! a line by, on the menu book the publish compiler builds and the tax table the store holds. A
//! quote is advisory: the store's priced line stays the record.
//!
//! A quote names catalog ids, prices and names (T2). It carries no customer or employee data.

use pos_core::menu::{PricedLine, RepriceError, RequestedLine, reprice_line};
use pos_proto::enums::SalesChannel;
use pos_proto::menu::PriceListCode;
use pos_proto::money::Money;

use crate::fees::{SampleBillError, StoreFacts};

/// A line priced as the store would price it, with the item's own price beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineQuote {
    /// The item's price for one on the channel, before any option: the placement's typed or
    /// derived price.
    pub base_unit_price: Money,
    /// What the options add to one: the line's unit price less the item's own.
    pub options_unit_price: Money,
    /// The line exactly as [`reprice_line`] priced it.
    pub priced: PricedLine,
}

/// Prices `line` on `channel` at a store holding `facts`, from `price_list`'s catalog when the
/// book carries one, as the store prices a vendor's order that names it
/// ([ADR-0300](../../../docs/adr/0300-a-delivery-app-may-sell-from-its-own-price-list-derived-from-the-same-base.md)
/// decision 4), and from the channel's otherwise.
///
/// # Errors
///
/// [`SampleBillError::NotPublished`] when the store holds no tax table or menu, and
/// [`SampleBillError::Line`] for what the store would refuse the line for: an item not sold on the
/// channel, 86'd, sold only as an option, without a tax rate, or options that break a group's
/// rule. An open-price item is priced as the store prices it, from `line.typed_unit_price`.
pub fn quote_line(
    facts: &StoreFacts,
    channel: SalesChannel,
    price_list: Option<&PriceListCode>,
    line: &RequestedLine,
) -> Result<LineQuote, SampleBillError> {
    let rates = facts
        .tax_rates
        .as_ref()
        .ok_or(SampleBillError::NotPublished("tax"))?;
    let menu = facts
        .menu
        .as_ref()
        .ok_or(SampleBillError::NotPublished("menu"))?;
    let catalog = menu.catalog_for_price_list(channel, price_list);
    let priced = reprice_line(catalog, rates, channel, line).map_err(SampleBillError::Line)?;
    let entry =
        catalog
            .get(line.menu_item_id)
            .ok_or(SampleBillError::Line(RepriceError::UnknownItem(
                line.menu_item_id,
            )))?;
    // An open-price item is sold at the typed price, which `reprice_line` has held to its bounds.
    let base_unit_price = match (entry.codes.open_price, line.typed_unit_price) {
        (Some(_), Some(typed)) => typed,
        _ => entry.unit_price,
    };
    let options_unit_price = priced
        .unit_price
        .checked_sub(base_unit_price)
        .map_err(|error| SampleBillError::Line(RepriceError::Money(error)))?;
    Ok(LineQuote {
        base_unit_price,
        options_unit_price,
        priced,
    })
}
