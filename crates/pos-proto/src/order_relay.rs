// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `order_relay` node: how the cloud holds an order sent to the store from outside it
//! ([ADR-0061](../../../docs/adr/0061-order-relay.md),
//! [ADR-0377](../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)).
//!
//! The cloud reads it, not the edge, which ignores it as every node it does not know.

use core::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// How long, in milliseconds, a sender's request waits for the store's answer when the store does not
/// say.
pub const DEFAULT_WAIT_MS: u64 = 3_000;

/// How long, in seconds, a vendor's or partner's order waits to be handed to the store when the store
/// does not say.
pub const DEFAULT_QUEUED_ORDER_EXPIRY_SECS: u32 = 600;

/// The values `queued_order_expiry_secs` takes beside `0`, which never expires one.
pub const QUEUED_ORDER_EXPIRY_SECS: RangeInclusive<u32> = 60..=86_400;

/// The `order_relay` node.
///
/// No `deny_unknown_fields`, as for every published node. A value of the wrong kind reads as absent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedOrderRelay {
    /// Whether the store takes orders from outside it at all. Read it through [`Self::enabled`].
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<bool>,
    /// How long a sender's request waits for the store's answer. Read it through [`Self::wait_ms`].
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub wait_ms: Option<u64>,
    /// How long a vendor's or partner's order waits to be handed to the store, in seconds. Read it
    /// through [`Self::queued_order_expiry_secs`].
    #[serde(
        default,
        deserialize_with = "lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub queued_order_expiry_secs: Option<u32>,
}

impl PublishedOrderRelay {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "order_relay";

    /// The node `document` carries under [`Self::NODE`], or the empty node when it has none that reads.
    #[must_use]
    pub fn of(document: &serde_json::Value) -> Self {
        document
            .get(Self::NODE)
            .filter(|node| node.is_object())
            .and_then(|node| Self::deserialize(node).ok())
            .unwrap_or_default()
    }

    /// Whether the store takes orders from outside it: it does unless the node says not.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }

    /// How long a sender's request waits for the store's answer: [`DEFAULT_WAIT_MS`] when absent.
    #[must_use]
    pub fn wait_ms(&self) -> u64 {
        self.wait_ms.unwrap_or(DEFAULT_WAIT_MS)
    }

    /// How long a vendor's or partner's order waits to be handed to the store: `None` when it waits for
    /// ever (`0`), and [`DEFAULT_QUEUED_ORDER_EXPIRY_SECS`] when absent or outside
    /// [`QUEUED_ORDER_EXPIRY_SECS`].
    #[must_use]
    pub fn queued_order_expiry_secs(&self) -> Option<u32> {
        match self.queued_order_expiry_secs {
            Some(0) => None,
            Some(secs) if QUEUED_ORDER_EXPIRY_SECS.contains(&secs) => Some(secs),
            _ => Some(DEFAULT_QUEUED_ORDER_EXPIRY_SECS),
        }
    }
}

/// A value of the wrong kind as an absent one.
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::PublishedOrderRelay;

    #[test]
    fn an_absent_or_misshapen_node_reads_as_the_defaults() {
        for document in [
            json!({}),
            json!({ "order_relay": [] }),
            json!({ "order_relay": { "enabled": "no", "wait_ms": -1, "queued_order_expiry_secs": "9" } }),
        ] {
            let relay = PublishedOrderRelay::of(&document);
            assert!(relay.enabled(), "{document}");
            assert_eq!(relay.wait_ms(), 3_000);
            assert_eq!(relay.queued_order_expiry_secs(), Some(600));
        }
    }

    #[test]
    fn the_expiry_has_bounds_and_an_off() {
        for (published, read) in [
            (0, None),
            (59, Some(600)),
            (60, Some(60)),
            (86_400, Some(86_400)),
            (86_401, Some(600)),
        ] {
            let document = json!({ "order_relay": { "queued_order_expiry_secs": published } });
            let relay = PublishedOrderRelay::of(&document);
            assert_eq!(relay.queued_order_expiry_secs(), read, "{published}");
        }
    }
}
