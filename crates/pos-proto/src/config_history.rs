// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The published `config_history` config node: how many of a store's published configuration
//! versions the cloud keeps ([ADR-0306](../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
//! decision 6).
//!
//! The cloud applies it, not the edge: on each publish it keeps the newest
//! [`PublishedConfigHistory::versions_kept`] versions of the store's history and deletes the older
//! ones. A version it no longer keeps can no longer be listed, compared or rolled back to in the
//! console, and a store holding one is sent a full snapshot rather than a delta. An edge ignores
//! the node, as it ignores every node it does not know.
//!
//! # Never fewer than a delta needs
//!
//! A store within *K* versions of current is sent a delta computed from the version it holds, so
//! the cloud must keep *K* + 1 versions at the least ([ADR-0033](../../../docs/adr/0033-config-tree.md)).
//! The lower bound is that figure at the default *K* of 20, and the cloud also never keeps fewer
//! than *K* + 1 for a tree whose *K* is larger.

use core::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The versions a store's history may keep, both bounds included. Twenty-one at the least: the
/// current version and the twenty a delta may be computed from at the default *K*. Ten thousand at
/// the most, so a stray digit cannot keep every document a tenant ever published.
pub const VERSIONS_KEPT: RangeInclusive<i64> = 21..=10_000;

/// The versions kept when nothing sets a figure (ADR-0306 decision 6): enough to roll a store back
/// past a busy week of publishes, at a cost in disk only.
pub const DEFAULT_VERSIONS_KEPT: u32 = 100;

/// The `config_history` node.
///
/// No `deny_unknown_fields`, as for every published node: a reader on an older release applies a
/// node that carries a field it does not know, rather than refusing the whole document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedConfigHistory {
    /// How many versions the cloud keeps. Read it through
    /// [`PublishedConfigHistory::versions_kept`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions_kept: Option<i64>,
}

impl PublishedConfigHistory {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "config_history";

    /// The node `document` carries under [`Self::NODE`], or the empty node when the document has
    /// none or it is not an object.
    #[must_use]
    pub fn of(document: &serde_json::Value) -> Self {
        document
            .get(Self::NODE)
            .filter(|node| node.is_object())
            .and_then(|node| serde_json::from_value(node.clone()).ok())
            .unwrap_or_default()
    }

    /// How many versions the cloud keeps: the node's number when it is within [`VERSIONS_KEPT`],
    /// and [`DEFAULT_VERSIONS_KEPT`] otherwise.
    #[must_use]
    pub fn versions_kept(&self) -> u32 {
        self.versions_kept
            .filter(|kept| VERSIONS_KEPT.contains(kept))
            .and_then(|kept| u32::try_from(kept).ok())
            .unwrap_or(DEFAULT_VERSIONS_KEPT)
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_VERSIONS_KEPT, PublishedConfigHistory, VERSIONS_KEPT};
    use serde_json::json;

    #[test]
    fn an_absent_node_or_field_keeps_the_default_and_stays_off_the_wire() {
        assert_eq!(
            PublishedConfigHistory::of(&json!({})).versions_kept(),
            DEFAULT_VERSIONS_KEPT
        );
        assert_eq!(
            PublishedConfigHistory::of(&json!({ "config_history": [] })).versions_kept(),
            DEFAULT_VERSIONS_KEPT,
            "a node that is not an object carries no field"
        );
        assert_eq!(
            serde_json::to_string(&PublishedConfigHistory::default()).expect("serialise"),
            "{}"
        );
    }

    #[test]
    fn a_figure_within_its_bounds_is_read_and_one_outside_them_is_the_default() {
        for (published, read) in [
            (json!(21), 21),
            (json!(250), 250),
            (json!(10_000), 10_000),
            (json!(20), DEFAULT_VERSIONS_KEPT),
            (json!(10_001), DEFAULT_VERSIONS_KEPT),
            (json!(-5), DEFAULT_VERSIONS_KEPT),
            (json!("50"), DEFAULT_VERSIONS_KEPT),
        ] {
            let document = json!({ "config_history": { "versions_kept": published } });
            assert_eq!(
                PublishedConfigHistory::of(&document).versions_kept(),
                read,
                "{published}"
            );
        }
    }

    #[test]
    fn the_default_is_within_the_bounds_and_the_bounds_keep_a_delta_at_the_default_k() {
        assert!(VERSIONS_KEPT.contains(&i64::from(DEFAULT_VERSIONS_KEPT)));
        // ADR-0033's default K is 20: the current version and the twenty behind it.
        assert_eq!(*VERSIONS_KEPT.start(), 21);
    }
}
