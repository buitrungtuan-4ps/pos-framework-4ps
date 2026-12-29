// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `kitchen` node
//! ([ADR-0364](../../../docs/adr/0364-a-bumped-ticket-comes-back-for-a-minute.md) decision 4): how
//! long after a bump the ticket can still be brought back.
//!
//! A paid order and its guest note are held for the same length, which is why the most is low.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The values `recall_seconds` may take. At zero nothing can be brought back.
pub const RECALL_SECONDS: RangeInclusive<i64> = 0..=300;

/// What `recall_seconds` is where the store sets none.
pub const DEFAULT_RECALL_SECONDS: i64 = 60;

/// The `kitchen` node.
///
/// No `deny_unknown_fields`, as for every published node. A value of the wrong kind, or a number
/// outside [`RECALL_SECONDS`], reads as absent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedKitchen {
    /// How long after a bump its ticket can be brought back, in seconds. Read it through
    /// [`Self::recall_seconds`].
    #[serde(
        default,
        deserialize_with = "whole",
        skip_serializing_if = "Option::is_none"
    )]
    pub recall_seconds: Option<i64>,
}

impl PublishedKitchen {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "kitchen";

    /// How long after a bump its ticket can be brought back: the node's number within
    /// [`RECALL_SECONDS`], and [`DEFAULT_RECALL_SECONDS`] otherwise.
    #[must_use]
    pub fn recall_seconds(&self) -> u32 {
        self.recall_seconds
            .filter(|seconds| RECALL_SECONDS.contains(seconds))
            .and_then(|seconds| u32::try_from(seconds).ok())
            .unwrap_or(60)
    }
}

fn whole<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?.as_i64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bump_can_be_brought_back_for_a_minute_unless_the_node_says_otherwise() {
        for (text, seconds) in [
            ("{}", 60),
            (r#"{ "recall_seconds": 0 }"#, 0),
            (r#"{ "recall_seconds": 300 }"#, 300),
            (r#"{ "recall_seconds": -1 }"#, 60),
            (r#"{ "recall_seconds": 301 }"#, 60),
            (r#"{ "recall_seconds": "30" }"#, 60),
        ] {
            let node: PublishedKitchen = serde_json::from_str(text).unwrap_or_default();
            assert_eq!(node.recall_seconds(), seconds, "{text}");
        }
        assert_eq!(
            i64::from(PublishedKitchen::default().recall_seconds()),
            DEFAULT_RECALL_SECONDS
        );
    }
}
