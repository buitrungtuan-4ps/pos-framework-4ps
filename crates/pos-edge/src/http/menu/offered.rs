// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order types and sale sources `GET /api/menu` offers the till
//! ([ADR-0260](../../../../../docs/adr/0260-order-types-and-sale-sources-are-published-lists.md)).

use serde::Serialize;

use pos_proto::text::DisplayName;

/// An order type as the counter offers it (ADR-0260).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(super) struct OfferedOrderType {
    /// Its `ORDER_TYPE_*` token, which `POST /api/orders` takes as `order_type`.
    order_type: String,
    /// Its base kind, `ORDER_TYPE_DINE_IN`, `_TAKEAWAY` or `_DELIVERY`, which sets the channel.
    base_order_type: String,
    /// Its names by language; empty for a built-in the store left unnamed.
    names: std::collections::BTreeMap<String, String>,
    /// Whether it is the store's default.
    default: bool,
}

/// A sale source as the till offers it (ADR-0260).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(super) struct OfferedSource {
    /// Its `SALE_SOURCE_*` token, which `POST /api/orders` takes as `sale_source`.
    source: String,
    /// Its names by language.
    names: std::collections::BTreeMap<String, String>,
}

fn names_of(
    names: &std::collections::BTreeMap<String, DisplayName>,
) -> std::collections::BTreeMap<String, String> {
    names
        .iter()
        .map(|(language, name)| (language.clone(), name.as_str().to_owned()))
        .collect()
}

/// The active types, the default first and otherwise in the store's order.
pub(super) fn offered_types(
    lists: &pos_proto::order_channels::PublishedOrderChannels,
) -> Vec<OfferedOrderType> {
    let mut types: Vec<_> = lists
        .order_types()
        .into_iter()
        .filter(|kept| kept.active)
        .map(|kept| OfferedOrderType {
            order_type: kept.order_type.as_str().to_owned(),
            base_order_type: kept.base_order_type.as_str().to_owned(),
            names: names_of(&kept.names),
            default: kept.default,
        })
        .collect();
    types.sort_by_key(|offered| !offered.default);
    types
}

/// The active sources the till may record, in the store's order.
pub(super) fn offered_sources(
    lists: &pos_proto::order_channels::PublishedOrderChannels,
) -> Vec<OfferedSource> {
    lists
        .sources
        .iter()
        .filter(|kept| lists.till_may_record(&kept.source))
        .map(|kept| OfferedSource {
            source: kept.source.as_str().to_owned(),
            names: names_of(&kept.names),
        })
        .collect()
}
