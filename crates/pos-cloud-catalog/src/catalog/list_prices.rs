// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A price typed for one item on one price list
//! ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
//! decision 1): ADR-0300's per-item override, kept apart from a placement's channel `prices` so that
//! no reader of those can take a list price for the channel's.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use pos_proto::enums::SalesChannel;
use pos_proto::menu::{MAX_PRICE_LISTS, PriceListCode};
use pos_proto::money::Money;
use pos_proto::wire_enum::{Open, WireEnum};

/// One item's price on one (channel, price list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ListPrice {
    /// The channel the list sits under.
    pub sales_channel: Open<SalesChannel>,
    /// The list.
    #[schema(value_type = String)]
    pub price_list_code: PriceListCode,
    /// The item's price per unit on the list. Integer [`Money`], zero or more.
    pub unit_price: Money,
}

/// Every reason `prices` cannot be a placement's list prices: at most [`MAX_PRICE_LISTS`], each on
/// a known channel, with a well-formed code and a price of zero or more, and one per (channel, list).
#[must_use]
pub fn list_price_violations(prices: &[ListPrice]) -> Vec<String> {
    let mut violations = Vec::new();
    if prices.len() > MAX_PRICE_LISTS {
        violations.push(format!(
            "list_prices takes at most {MAX_PRICE_LISTS} prices"
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, price) in prices.iter().enumerate() {
        if price.sales_channel.is_unrecognised()
            || price.sales_channel.known() == <SalesChannel as WireEnum>::UNSPECIFIED
        {
            violations.push(format!(
                "list_prices[{index}].sales_channel must be a SALES_CHANNEL_* token"
            ));
        }
        if !price.price_list_code.is_valid() {
            violations.push(format!(
                "list_prices[{index}].price_list_code must be 1-32 of A-Z, 0-9 and _, starting \
                 with a letter"
            ));
        }
        if price.unit_price.amount_minor < 0 {
            violations.push(format!(
                "list_prices[{index}].unit_price must be zero or more"
            ));
        }
        if !seen.insert((
            price.sales_channel.to_string(),
            price.price_list_code.as_str(),
        )) {
            violations.push(format!(
                "list_prices[{index}] repeats a channel and price list: one price each"
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use pos_proto::enums::SalesChannel;
    use pos_proto::menu::PriceListCode;
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::wire_enum::Open;

    use super::{ListPrice, list_price_violations};

    fn price(channel: &str, code: &str, amount: i64) -> ListPrice {
        ListPrice {
            sales_channel: Open::<SalesChannel>::parse(channel),
            price_list_code: serde_json::from_value(serde_json::json!(code)).expect("a string"),
            unit_price: Money::new(CurrencyCode::VND, amount),
        }
    }

    #[test]
    fn a_list_price_is_one_per_channel_and_list_on_a_known_channel_at_zero_or_more() {
        let delivery = "SALES_CHANNEL_DELIVERY";
        assert!(
            list_price_violations(&[
                price(delivery, "APP_A", 185_000),
                price(delivery, "APP_B", 0)
            ])
            .is_empty()
        );
        assert_eq!(
            list_price_violations(&[price(delivery, "APP_A", 1), price(delivery, "APP_A", 2)])
                .len(),
            1,
            "a repeat"
        );
        assert_eq!(
            list_price_violations(&[price(delivery, "app_a", -1)]).len(),
            2
        );
        assert_eq!(
            list_price_violations(&[price("SALES_CHANNEL_MOON", "APP_A", 1)]).len(),
            1
        );
        assert!(PriceListCode::parse("APP_A").is_some());
    }
}
