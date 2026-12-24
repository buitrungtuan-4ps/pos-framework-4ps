// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The price lists a store's delivery connections name that its published menu does not carry
//! ([ADR-0302](../../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
//! decision 5). A warning, never a refusal: such a vendor's orders are priced at the channel's
//! prices, the owner's fallback, so the publish goes ahead and the console says so.

use std::collections::BTreeSet;

use pos_proto::vendors::PublishedVendors;
use serde::Serialize;
use serde_json::Value;

/// One delivery connection naming a price list the store's menu does not carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub(super) struct UnknownPriceList {
    /// The connection, which is the vendor's id on the store (ADR-0215 decision 1).
    pub(super) connection_id: String,
    /// The code it names.
    pub(super) price_list_code: String,
}

/// Each vendor in `vendors` whose `price_list_code` no catalog in the `menu` node of `effective`,
/// the store's merged configuration, carries, in the node's order. A store with no menu carries
/// none.
pub(super) fn unknown_price_lists(
    vendors: &PublishedVendors,
    effective: &Value,
) -> Vec<UnknownPriceList> {
    let carried: BTreeSet<&str> = effective
        .get("menu")
        .and_then(|menu| menu.get("price_lists"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|list| list.get("price_list_code").and_then(Value::as_str))
        .collect();
    vendors
        .vendors()
        .iter()
        .filter_map(|vendor| {
            let code = vendor.price_list_code.as_ref()?;
            (!carried.contains(code.as_str())).then(|| UnknownPriceList {
                connection_id: vendor.vendor_id.to_string(),
                price_list_code: code.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::VendorId;
    use pos_proto::menu::PriceListCode;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;
    use pos_proto::vendors::{PublishedVendor, PublishedVendors};
    use pos_proto::wire_enum::Open;

    use super::{UnknownPriceList, unknown_price_lists};

    fn vendor(n: u128, list: Option<&str>) -> PublishedVendor {
        PublishedVendor {
            vendor_id: VendorId::new(Ulid::from_u128(n)),
            display_name: DisplayName::new("Sandbox delivery"),
            staff_confirm: false,
            prep_minutes: 20,
            kitchen_release: Open::default(),
            price_source: Open::default(),
            price_difference_bps: 0,
            payment: Open::default(),
            commission_bps: 0,
            price_list_code: list.and_then(PriceListCode::parse),
        }
    }

    #[test]
    fn a_connection_naming_a_list_the_menu_does_not_carry_is_named() {
        let vendors = PublishedVendors::new(vec![
            vendor(1, Some("APP_A")),
            vendor(2, Some("APP_Z")),
            vendor(3, None),
        ]);
        let effective = serde_json::json!({ "menu": { "catalogs": [], "price_lists": [
            { "sales_channel": "SALES_CHANNEL_DELIVERY", "price_list_code": "APP_A", "catalog": {} }
        ] } });
        assert_eq!(
            unknown_price_lists(&vendors, &effective),
            [UnknownPriceList {
                connection_id: VendorId::new(Ulid::from_u128(2)).to_string(),
                price_list_code: "APP_Z".to_owned(),
            }]
        );
        assert_eq!(
            unknown_price_lists(&vendors, &serde_json::Value::Null).len(),
            2,
            "a store with no menu carries no list"
        );
    }
}
