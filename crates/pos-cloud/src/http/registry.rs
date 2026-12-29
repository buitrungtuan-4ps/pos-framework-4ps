// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The org registry (`/admin/tenants`, `/admin/brands`, `/admin/stores` and a store's devices,
//! ADR-0065).
//!
//! The state, the router, the request bodies and the store-error helpers are here.

use pos_cloud_config::config_drafts::ConfigDrafts;
use std::sync::Arc;

use axum::Router;
use axum::response::Response;
use axum::routing::get;
use brands::{admin_create_brand, admin_list_brands, admin_update_brand};
use devices::{admin_create_device, admin_list_devices, admin_update_device};
use pos_cloud_api::response::api_error;
use pos_cloud_config::route::registry_error_response;
use pos_cloud_people::routes::StorePeople;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use role_presets::{admin_add_role_presets, admin_list_standard_roles};
use serde::Deserialize;
use stores::{admin_create_store, admin_list_stores, admin_update_store};
use tenants::{admin_create_tenant, admin_list_tenants, admin_update_tenant};

use crate::audit::AuditRecorder;
use crate::auth::admin::AdminStore;
use crate::registry::RegistryStore;
use crate::starting_roles::StartingRoles;
use crate::starting_settings::StartingSettings;

mod brands;
mod devices;
mod role_presets;
mod stores;
mod tenants;

// The handlers the console's OpenAPI document names.
pub(crate) use brands::{
    __path_admin_create_brand, __path_admin_list_brands, __path_admin_update_brand,
};
pub(crate) use devices::{
    __path_admin_create_device, __path_admin_list_devices, __path_admin_update_device,
};
pub(crate) use role_presets::{__path_admin_add_role_presets, __path_admin_list_standard_roles};
pub(crate) use stores::{
    __path_admin_create_store, __path_admin_list_stores, __path_admin_update_store,
};
pub(crate) use tenants::{
    __path_admin_create_tenant, __path_admin_list_tenants, __path_admin_update_tenant,
};

// --- Org registry (`/admin/tenants|brands|stores`, ADR-0065) ------------------------------------

/// The collaborators the registry routes need, stated independently of [`CloudApp`]: the registry
/// store, plus the admin and clock stores every route's session guard uses. Like [`device_router`],
/// it carries its own state and is merged into the main router rather than adding a `CloudApp` generic.
#[derive(Clone)]
struct RegistryState<Rg, A, C> {
    registry: Rg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
    /// Gives a tenant created here its six starting roles
    /// ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)).
    starting_roles: Arc<dyn StartingRoles>,
    /// Gives a store created here the new-store values
    /// ([ADR-0266](../../../docs/adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)
    /// decision 1).
    starting_settings: Arc<dyn StartingSettings>,
    /// The saved, unpublished config node bodies an archived store's are deleted from
    /// ([ADR-0331](../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)
    /// decision 7).
    drafts: Arc<dyn ConfigDrafts>,
    /// Takes the staff out of an archived store's configuration, and puts them back into a restored one's
    /// (ADR-0362, amendment 1).
    people: Arc<dyn StorePeople>,
}

/// Builds the org-registry sub-router ([ADR-0065](../../../docs/adr/0065-cloud-org-registry.md)).
///
/// Every route is behind the super-admin session guard, and names a tenant the admin-is-global way
/// ([ADR-0060](../../../docs/adr/0060-cloud-back-office-dashboard.md)): a `?tenant_id=` query for the
/// listings, the request body for a create. Device routes nest under their store, so they never
/// collide with the `/admin/devices/proposals` onboarding queue ([`device_router`](crate::http::device_router)). A tenant created
/// here is given its six starting roles through `starting_roles`
/// ([`crate::starting_roles`]), and a store created here its new-store values through
/// `starting_settings` ([`crate::starting_settings`]). A store archived here loses its config
/// drafts, kept in `drafts`, and its staff, whom `people` publishes again once it is restored.
pub fn registry_router<Rg, A, C>(
    registry: Rg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
    starting_roles: Arc<dyn StartingRoles>,
    starting_settings: Arc<dyn StartingSettings>,
    (drafts, people): (Arc<dyn ConfigDrafts>, Arc<dyn StorePeople>),
) -> Router
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/tenants",
            get(admin_list_tenants::<Rg, A, C>).post(admin_create_tenant::<Rg, A, C>),
        )
        .route(
            "/admin/tenants/{tenant_id}",
            axum::routing::patch(admin_update_tenant::<Rg, A, C>),
        )
        .route(
            "/admin/brands",
            get(admin_list_brands::<Rg, A, C>).post(admin_create_brand::<Rg, A, C>),
        )
        .route(
            "/admin/brands/{brand_id}",
            axum::routing::patch(admin_update_brand::<Rg, A, C>),
        )
        .route(
            "/admin/stores",
            get(admin_list_stores::<Rg, A, C>).post(admin_create_store::<Rg, A, C>),
        )
        .route(
            "/admin/stores/{store_id}",
            axum::routing::patch(admin_update_store::<Rg, A, C>),
        )
        .route(
            "/admin/stores/{store_id}/devices",
            get(admin_list_devices::<Rg, A, C>).post(admin_create_device::<Rg, A, C>),
        )
        // The role presets a tenant lacks, added as ordinary roles (ADR-0266 decision 3).
        .route(
            "/admin/role-presets",
            axum::routing::post(admin_add_role_presets::<Rg, A, C>),
        )
        // The standard role set, read-only (ADR-0294 decision 1).
        .route(
            "/admin/standard-roles",
            get(admin_list_standard_roles::<Rg, A, C>),
        )
        .route(
            "/admin/stores/{store_id}/devices/{device_id}",
            axum::routing::patch(admin_update_device::<Rg, A, C>),
        )
        .with_state(RegistryState {
            registry,
            admin,
            clock,
            audit,
            starting_roles,
            starting_settings,
            drafts,
            people,
        })
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct CreateTenantRequest {
    name: String,
    /// The language the tenant's starting roles are named in, a language tag such as `vi`. The
    /// console sends the one it is shown in. Absent, or one the console's language packs do not
    /// carry, names them in English. Nothing about the tenant records it.
    #[serde(default)]
    language: Option<String>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct UpdateEntityRequest {
    name: String,
    status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct CreateBrandRequest {
    tenant_id: String,
    name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct UpdateBrandRequest {
    tenant_id: String,
    name: String,
    status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct CreateStoreRequest {
    tenant_id: String,
    brand_id: Option<String>,
    name: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct UpdateStoreRequest {
    tenant_id: String,
    brand_id: Option<String>,
    name: String,
    status: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct CreateDeviceRequest {
    tenant_id: String,
    name: String,
    kind: String,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct UpdateDeviceRequest {
    tenant_id: String,
    name: String,
    kind: String,
    status: String,
}

/// The `503` returned when OS entropy is unavailable to mint an id.
fn registry_entropy_unavailable() -> Response {
    tracing::error!("could not read OS entropy to mint a registry id");
    api_error(
        ErrorStatus::Unavailable,
        "the registry service is unavailable",
    )
}
