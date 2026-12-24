// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The values a new store starts with
//! ([ADR-0266](../../../docs/adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)
//! decision 1, [ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 1).
//!
//! `POST /admin/stores` gives every store it creates the new-store values, as
//! `POST /admin/settings/presets` does, so a store created by a script or a partner starts with
//! `permissions.enforced = true` like one the console's wizard creates. The registry routes hold
//! the seam below, as they hold [`StartingRoles`](crate::starting_roles::StartingRoles), without a
//! settings-store type parameter.

use core::fmt;
use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::{StoreId, TenantId};

/// Why a new store's values were not given: a store the settings write or its publish needed
/// could not be reached. The store itself exists; `POST /admin/settings/presets` gives them later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartingSettingsUnavailable;

impl fmt::Display for StartingSettingsUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a new store's starting values could not be written")
    }
}

impl std::error::Error for StartingSettingsUnavailable {}

/// What a new store was given: the settings written at its own scope, and whether its publish
/// reached its configuration. `POST /admin/stores` answers it as the created store's
/// `new_store_values`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct NewStoreValues {
    /// The setting keys written, in the register's order.
    pub applied: Vec<String>,
    /// `false` when the settings were written but the store could not be republished; the next
    /// settings publish to the store carries them.
    pub published: bool,
}

/// Gives a new store the values the owner chose for a new store, behind an object-safe seam.
pub trait StartingSettings: Send + Sync {
    /// Writes each new-store value `store` does not already set at its own scope and republishes
    /// it; answers what was written. Idempotent: a second call writes nothing.
    fn give<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
    ) -> Pin<
        Box<dyn Future<Output = Result<NewStoreValues, StartingSettingsUnavailable>> + Send + 'a>,
    >;
}
