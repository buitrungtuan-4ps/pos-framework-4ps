// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry for how many configuration versions the cloud keeps
//! ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
//! decision 6), apart from `nodes.rs`, which is at its size limit.

use crate::config_history::{DEFAULT_VERSIONS_KEPT, PublishedConfigHistory, VERSIONS_KEPT};

use super::{EVERY_RELEASE, STORE_WIDE, Setting, SettingShape, SettingUnit};

/// The `config_history` node's `versions_kept`.
pub(super) fn config_history_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedConfigHistory::NODE,
        field: "versions_kept",
        shape: SettingShape::Int {
            min: *VERSIONS_KEPT.start(),
            max: *VERSIONS_KEPT.end(),
            unit: SettingUnit::Count,
            default: i64::from(DEFAULT_VERSIONS_KEPT),
            // No store is given another figure: every store keeps the default until HQ sets one.
            preset: None,
        },
        scopes: STORE_WIDE,
        // The cloud applies it, so the release a store runs does not decide it.
        since: EVERY_RELEASE,
        confirm: None,
        summary: "How many of a store's published configuration versions the cloud keeps, from \
                  21 to 10,000. Each publish deletes the older ones: a version no longer kept \
                  cannot be listed, compared or rolled back to, and a store still holding one is \
                  sent its whole configuration. The cloud applies it whatever release a store \
                  runs.",
    }]
}
