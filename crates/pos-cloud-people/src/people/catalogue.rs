// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The permission catalogue a role template draws from: the `pos-core` [`Permission`] metadata (§9),
//! as the console offers it and as a role write checks it.

use serde::Serialize;

use pos_core::permission::Permission;

/// One entry of the permission catalogue the console offers when authoring a role. Mirrors the
/// `pos-core` [`Permission`] metadata (§9) so the console renders permissions grouped, with their
/// risk and PIN policy, from the framework's own source of truth rather than a hand-kept UI list.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PermissionInfo {
    /// The stable `domain.resource.action` id a role template stores.
    pub id: &'static str,
    /// The group token the dashboard groups by (e.g. `BILLING`).
    pub group: &'static str,
    /// The risk token (`LOW`/`MEDIUM`/`HIGH`).
    pub risk: &'static str,
    /// Whether the permission always demands a PIN at the point of use, whatever the role.
    pub pin_required: bool,
    /// A one-line description for the dashboard.
    pub description: &'static str,
}

/// The full `pos-core` permission catalogue (§9), in declaration order — the fixed set a role template
/// may draw from. The console offers these and stores a subset; it never invents a string.
#[must_use]
pub fn permission_catalogue() -> Vec<PermissionInfo> {
    Permission::ALL
        .iter()
        .map(|permission| {
            let meta = permission.meta();
            PermissionInfo {
                id: meta.id,
                group: meta.group.as_token(),
                risk: meta.risk.as_token(),
                pin_required: meta.pin_required,
                description: meta.description,
            }
        })
        .collect()
}

/// Whether `id` is a known `pos-core` permission id. Used to reject a role template that names a
/// permission outside the catalogue (§9) before it is stored.
#[must_use]
pub fn is_known_permission(id: &str) -> bool {
    Permission::ALL
        .iter()
        .any(|permission| permission.meta().id == id)
}

/// Whether `id` is a `pos-core` permission whose catalogue entry is PIN-flagged.
///
/// Only such a permission may be granted **with approval**
/// ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)
/// decision 4). The flag is also where the console's role editor starts a newly ticked permission,
/// and nothing more: the route stores what it is sent. An unknown id is not PIN-flagged.
#[must_use]
pub fn is_pin_flagged_permission(id: &str) -> bool {
    Permission::ALL
        .iter()
        .any(|permission| permission.meta().id == id && permission.meta().pin_required)
}
