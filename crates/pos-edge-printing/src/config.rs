// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Where the value in force of a setting comes from, and the log line that says so. Moved out of
//! `pos_edge::config`, which re-exports both.

/// The `tracing` target this module logs under: the path it had in `pos_edge`, kept when it moved
/// into this crate so log filters and dashboards see the same target.
const LOG_TARGET: &str = "pos_edge::config";

/// Where the value in force of a setting comes from
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 6), in the order the edge chooses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueSource {
    /// The store's configuration sets it, and it wins.
    Published,
    /// The configuration sets none: the default.
    Default,
}

impl ValueSource {
    /// The words the log gives it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Published => "the store's configuration",
            Self::Default => "the default",
        }
    }
}

/// Says which value of `setting` is in force and where it comes from: once at start-up, and again
/// whenever it changes ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 6).
pub fn log_in_force(setting: &'static str, value: u64, source: ValueSource) {
    tracing::info!(target: LOG_TARGET, setting, value, from = source.as_str(), "{setting} in force");
}
