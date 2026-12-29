// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The published `people` config node: how long a person who has left keeps their name and staff code
//! ([ADR-0362](../../../docs/adr/0362-what-is-kept-of-a-person-who-has-left.md) decision 3).
//!
//! The cloud applies it, not the edge: once a day it masks each person archived for longer than
//! [`PublishedPeople::archived_kept_days`]. An edge ignores the node, as it ignores every node it does
//! not know.

use core::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// The days the setting takes, both bounds included: `0` is off, and a hundred years is the most.
pub const ARCHIVED_KEPT_DAYS: RangeInclusive<i64> = 0..=36_500;

/// The `people` node.
///
/// No `deny_unknown_fields`, as for every published node: a reader on an older release applies a
/// node that carries a field it does not know, rather than refusing the whole document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedPeople {
    /// The days, `0` for off. Read it through [`PublishedPeople::archived_kept_days`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_kept_days: Option<i64>,
}

impl PublishedPeople {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "people";

    /// For how many days after they are archived a person keeps their name and code, or `None` when
    /// nobody is masked: nothing is set, or what is set is `0` or outside [`ARCHIVED_KEPT_DAYS`].
    /// Masking cannot be undone, so a figure this cannot read masks nobody.
    #[must_use]
    pub fn archived_kept_days(&self) -> Option<u32> {
        self.archived_kept_days
            .filter(|days| *days > 0 && ARCHIVED_KEPT_DAYS.contains(days))
            .and_then(|days| u32::try_from(days).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::PublishedPeople;

    #[test]
    fn nobody_is_masked_until_a_period_is_set() {
        let read = |archived_kept_days| PublishedPeople { archived_kept_days }.archived_kept_days();
        assert_eq!(read(None), None);
        assert_eq!(read(Some(0)), None);
        assert_eq!(read(Some(-1)), None);
        assert_eq!(read(Some(36_501)), None);
        assert_eq!(read(Some(1)), Some(1));
        assert_eq!(read(Some(36_500)), Some(36_500));
    }
}
