// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store whose country changed runs its new country's values
//! ([ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 4).
//!
//! A value written at a country reaches the stores whose published `locale` names it. The locale
//! publish route holds the seam below, as the registry routes hold
//! [`StartingSettings`](crate::starting_settings::StartingSettings), without a settings-store type
//! parameter: when a publish changes or first sets a store's country, it republishes the store's
//! settings in the same request, so the old country's values stop reaching it and the new one's
//! start without a hand step.

use core::fmt;
use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::{StoreId, TenantId};

/// Why a store's settings were not republished: a store the resolve or the publish needed could not
/// be reached. The locale stays published; the next settings publish to the store carries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsRepublishUnavailable;

impl fmt::Display for SettingsRepublishUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a store's settings could not be republished")
    }
}

impl std::error::Error for SettingsRepublishUnavailable {}

/// Republishes one store's settings, resolved where the store sits now, behind an object-safe seam.
pub trait SettingsRepublish: Send + Sync {
    /// Resolves `store`'s settings against its current brand, groups and country, and publishes
    /// them. Idempotent: a store whose values did not change is given no new version.
    fn republish<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
    ) -> Pin<Box<dyn Future<Output = Result<(), SettingsRepublishUnavailable>> + Send + 'a>>;
}
