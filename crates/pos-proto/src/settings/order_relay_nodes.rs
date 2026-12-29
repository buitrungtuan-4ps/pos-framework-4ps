// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry on the `order_relay` node
//! ([ADR-0377](../../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)).

use crate::order_relay::{
    DEFAULT_QUEUED_ORDER_EXPIRY_SECS, PublishedOrderRelay, QUEUED_ORDER_EXPIRY_SECS,
};

use super::{EVERY_RELEASE, STORE_WIDE, Setting, SettingShape, SettingUnit};

/// The `order_relay` node's `queued_order_expiry_secs`.
pub(super) fn order_relay_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedOrderRelay::NODE,
        field: "queued_order_expiry_secs",
        shape: SettingShape::Int {
            min: 0,
            max: i64::from(*QUEUED_ORDER_EXPIRY_SECS.end()),
            unit: SettingUnit::Seconds,
            default: i64::from(DEFAULT_QUEUED_ORDER_EXPIRY_SECS),
            preset: None,
        },
        scopes: STORE_WIDE,
        // The cloud applies it, so the release a store runs does not decide it.
        since: EVERY_RELEASE,
        confirm: None,
        summary: "How long an order from a delivery vendor or a partner waits in the cloud to be \
                  handed to the store server. Past it the order is refused, its vendor is told, and \
                  the kitchen never sees it. It is not when the food is wanted. `600`, the default, \
                  is ten minutes; keep it shorter than the vendor's own window. `0` lets an order \
                  wait for as long as the store is away. From `1` to `59` reads as the default. A \
                  guest's QR order has its own, `qr.queued_order_expiry_secs`.",
    }]
}
