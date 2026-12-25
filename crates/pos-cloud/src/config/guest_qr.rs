// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR page's deployment limits in `cloud.toml`
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)):
//! what protects one replica, as opposed to what a store decides, which is its published `qr`
//! settings. The `[guest_qr]` table; each key has a default.

use serde::Deserialize;

/// How many built guest menus a replica keeps, when the config does not say.
const fn default_menu_cache_entries() -> usize {
    crate::qr_http::DEFAULT_MENU_CACHE_ENTRIES
}

/// How many order status streams a replica holds in all, when the config does not say (ADR-0317
/// decision 5).
const fn default_status_streams_max() -> usize {
    crate::qr_http::status::DEFAULT_STATUS_STREAMS_MAX
}

/// The most `status_streams_max` takes.
const STATUS_STREAMS_MAX: usize = 100_000;

/// The most `menu_cache_entries` takes.
const MENU_CACHE_ENTRIES_MAX: usize = 100_000;

/// Where each table's order and read counters live (ADR-0317 decision 6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableLimit {
    /// In each replica's memory: exact, and right for one replica.
    #[default]
    Process,
    /// In PostgreSQL, shared by every replica: required with more than one.
    Shared,
}

/// The guest QR page's deployment limits.
#[derive(Debug, Clone, Deserialize)]
pub struct GuestQrConfig {
    /// How many built guest menus each replica keeps, from 0 (none) to 100,000 (ADR-0316
    /// decision 3); past it the oldest goes.
    #[serde(default = "default_menu_cache_entries")]
    pub menu_cache_entries: usize,
    /// Where each table's counters live: `"process"` (the default) or `"shared"`, which every
    /// deployment with more than one replica sets (ADR-0317 decision 6).
    #[serde(default)]
    pub table_limit: TableLimit,
    /// How many guest order status streams each replica holds in all, from 0 (none: every page
    /// reads the status instead) to 100,000 (ADR-0317 decision 5).
    #[serde(default = "default_status_streams_max")]
    pub status_streams_max: usize,
}

impl Default for GuestQrConfig {
    fn default() -> Self {
        Self {
            menu_cache_entries: default_menu_cache_entries(),
            table_limit: TableLimit::default(),
            status_streams_max: default_status_streams_max(),
        }
    }
}

impl GuestQrConfig {
    /// Refuses a value outside its range, so the boot stops rather than running on it.
    ///
    /// # Errors
    ///
    /// A message naming the key.
    pub fn validate(&self) -> Result<(), String> {
        if self.menu_cache_entries > MENU_CACHE_ENTRIES_MAX {
            return Err(format!(
                "guest_qr.menu_cache_entries must be from 0 to {MENU_CACHE_ENTRIES_MAX}, not {}",
                self.menu_cache_entries
            ));
        }
        if self.status_streams_max > STATUS_STREAMS_MAX {
            return Err(format!(
                "guest_qr.status_streams_max must be from 0 to {STATUS_STREAMS_MAX}, not {}",
                self.status_streams_max
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{GuestQrConfig, TableLimit};

    #[test]
    fn an_absent_key_reads_its_default_and_an_out_of_range_one_is_refused() {
        let empty: GuestQrConfig = toml::from_str("").expect("parse");
        assert_eq!(empty.menu_cache_entries, 1_024);
        assert!(empty.validate().is_ok());
        let big: GuestQrConfig = toml::from_str("menu_cache_entries = 100001").expect("parse");
        assert!(big.validate().is_err());
        assert_eq!(empty.table_limit, TableLimit::Process);
        let shared: GuestQrConfig = toml::from_str("table_limit = \"shared\"").expect("parse");
        assert_eq!(shared.table_limit, TableLimit::Shared);
        assert!(toml::from_str::<GuestQrConfig>("table_limit = \"redis\"").is_err());
        assert_eq!(empty.status_streams_max, 2_000);
        let many: GuestQrConfig = toml::from_str("status_streams_max = 100001").expect("parse");
        assert!(many.validate().is_err());
    }
}
