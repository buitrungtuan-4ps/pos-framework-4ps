// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/stores/{store_id}/permissions/enforce` and `…/pause`: the only ways
//! `permissions.enforced` is written
//! ([ADR-0272](../../../../docs/adr/0272-a-store-moves-to-per-person-permissions-once-it-is-ready-and-the-switch-is-retired.md)).
//!
//! The setting is deprecated: it stays in the register and on the `permissions` node, the edge
//! still reads it, and `PUT` and `DELETE /admin/settings` refuse it (decision 2). A store moves to
//! enforcing only when its readiness read finds nobody on its roster who would be stuck (decision
//! 3), and the way back is a recorded pause at the store's own scope (decision 6). Both write the
//! store's own scope and republish the store, as a settings write does.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields};
use pos_country::CountryRegistry;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::settings::SettingScope;
use pos_proto::wire_enum::Open;
use serde::Deserialize;

use super::publish::{TenantLayout, publish_settings_to};
use super::{SettingsState, country_law, presets, publish_results_response, receipt};
use crate::audit::AuditRecorder;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::not_found;
use crate::people::{AssignmentStore, EmployeeStore, RoleTemplateStore};
use crate::registry::RegistryStore;
use crate::settings::{SettingValue, SettingsStore};
use crate::store_groups::StoreGroupStore;
use pos_cloud_config::package_pin::SettingsPackages;
use pos_cloud_config::route::settings_store_error_response;

/// The setting these routes alone write.
pub(super) const KEY: &str = "permissions.enforced";

/// The routes that write [`KEY`], named in the refusal the generic settings routes answer.
const ROUTES: &str = "POST /admin/stores/{store_id}/permissions/enforce or …/pause";

/// The refusal `PUT` and `DELETE /admin/settings` answer for [`KEY`] (ADR-0272 decision 2), or
/// `None` for any other setting.
pub(super) fn own_route_refusal(setting_key: &str) -> Option<Response> {
    (setting_key == KEY).then(|| {
        crate::http::setting_refusal::setting_refusal_response(
            &crate::settings::SettingRefusal::WrittenThroughItsRoute {
                setting_key: setting_key.to_owned(),
                route: ROUTES,
            },
        )
    })
}

/// What the switch routes write and publish with: the settings collaborators, as the settings
/// routes hold them.
#[derive(Debug, Clone)]
pub struct SwitchStores<St, Rg, Grp, Cfg> {
    /// The settings values.
    pub settings: St,
    /// The registry, which places a store under its brand.
    pub registry: Rg,
    /// The store groups, which place a store in its groups.
    pub groups: Grp,
    /// The config trees the store's settings are republished onto.
    pub config_trees: Cfg,
}

#[derive(Clone)]
struct SwitchState<P, St, Rg, Grp, Cfg, A, C> {
    people: P,
    inner: SettingsState<St, Rg, Grp, Cfg, A, C>,
}

/// Builds the router of the two routes that move a store to enforcing each person's own
/// permissions and pause it ([ADR-0272](../../../../docs/adr/0272-a-store-moves-to-per-person-permissions-once-it-is-ready-and-the-switch-is-retired.md)
/// decisions 4 and 6). Both need [`ConsolePermission::ManagePeople`] and are audited.
pub fn permissions_switch_router<P, St, Rg, Grp, Cfg, A, C>(
    people: P,
    stores: SwitchStores<St, Rg, Grp, Cfg>,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    // A publish reads no country rule: those check a written value, and these write `true` or
    // `false`, which every country allows.
    let countries = CountryRegistry::empty();
    Router::new()
        .route(
            "/admin/stores/{store_id}/permissions/enforce",
            post(admin_enforce_permissions::<P, St, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/stores/{store_id}/permissions/pause",
            post(admin_pause_permissions::<P, St, Rg, Grp, Cfg, A, C>),
        )
        .with_state(SwitchState {
            people,
            inner: SettingsState {
                settings: stores.settings,
                registry: stores.registry,
                groups: stores.groups,
                config_trees: stores.config_trees,
                admin,
                clock,
                audit,
                country_values: Arc::new(presets::country_setting_values(&countries)),
                country_forbidden: Arc::new(country_law::country_forbidden(&countries)),
                receipt: receipt::ReceiptChecks::without_grid(&countries),
            },
        })
}

/// The tenant a switch write is for.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(crate) struct PermissionsSwitchRequest {
    /// The store's tenant (a 26-character ULID).
    tenant_id: String,
}

#[utoipa::path(
    post,
    path = "/admin/stores/{store_id}/permissions/enforce",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.manage"))),
    params(("store_id" = String, Path, description = "The store (a 26-character ULID)")),
    request_body(content = PermissionsSwitchRequest, content_type = "application/json"),
    responses(
        (status = 200, body = pos_cloud_api::response::StoresPublished<super::SettingPublishResult>,
         description = "`permissions.enforced` is `true` at the store's own scope and the store is \
                        republished, with the same outcome as a settings write"),
        (status = 400, description = "store_id or tenant_id is not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "PERMISSIONS_NOT_READY: the store's permissions readiness is \
                                      not ready (somebody holds no role, an everyday act is held \
                                      by no role, or an act held with approval has nobody to \
                                      approve it). Nothing is written", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The people store, the settings store, the registry, the store \
                                      groups or the config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "people",
)]
/// `POST /admin/stores/{store_id}/permissions/enforce` — the store checks each person's own
/// permissions from now on, once nobody on its roster would be stuck (ADR-0272 decision 4).
async fn admin_enforce_permissions<P, St, Rg, Grp, Cfg, A, C>(
    State(state): State<SwitchState<P, St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Json(request): Json<PermissionsSwitchRequest>,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    switch(&state, &headers, (&store_id, &request.tenant_id), true).await
}

#[utoipa::path(
    post,
    path = "/admin/stores/{store_id}/permissions/pause",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.manage"))),
    params(("store_id" = String, Path, description = "The store (a 26-character ULID)")),
    request_body(content = PermissionsSwitchRequest, content_type = "application/json"),
    responses(
        (status = 200, body = pos_cloud_api::response::StoresPublished<super::SettingPublishResult>,
         description = "`permissions.enforced` is `false` at the store's own scope and the store is \
                        republished, with the same outcome as a settings write"),
        (status = 400, description = "store_id or tenant_id is not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "people",
)]
/// `POST /admin/stores/{store_id}/permissions/pause` — the recorded way back for a store that
/// turned out not ready: it decides with the store-wide set again until it is moved once more
/// (ADR-0272 decision 6).
async fn admin_pause_permissions<P, St, Rg, Grp, Cfg, A, C>(
    State(state): State<SwitchState<P, St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Json(request): Json<PermissionsSwitchRequest>,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    switch(&state, &headers, (&store_id, &request.tenant_id), false).await
}

/// Writes `on` at the store's own scope, after the readiness check when it moves the store to
/// enforcing, republishes the store and records who did it.
async fn switch<P, St, Rg, Grp, Cfg, A, C>(
    state: &SwitchState<P, St, Rg, Grp, Cfg, A, C>,
    headers: &HeaderMap,
    (store_id, tenant_id): (&str, &str),
    on: bool,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore,
    St: SettingsStore + SettingsPackages,
    Rg: RegistryStore,
    Grp: StoreGroupStore,
    Cfg: ConfigTreeStore,
    A: AdminStore,
    C: ClockSource,
{
    let inner = &state.inner;
    let context = match require_permission(
        &inner.admin,
        &inner.clock,
        headers,
        ConsolePermission::ManagePeople,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, store_id) =
        match parse_ulid_fields([("tenant_id", tenant_id), ("store_id", store_id)]) {
            Ok([tenant_id, store_id]) => (TenantId::new(tenant_id), StoreId::new(store_id)),
            Err(refusal) => return refusal,
        };
    let trees = &inner.config_trees;
    let layout = match TenantLayout::load(&inner.registry, &inner.groups, trees, tenant_id).await {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    if layout.placement(store_id).is_none() {
        return not_found("store");
    }
    if on {
        match crate::http::people::read_store_readiness(&state.people, tenant_id, store_id).await {
            Ok(readiness) if readiness.ready() => {}
            Ok(_) => {
                return api_error_with_details(
                    ErrorStatus::FailedPrecondition,
                    format!(
                        "store {store_id} is not ready to check each person's permissions: read \
                         its permissions readiness"
                    ),
                    &[("store_id", "PERMISSIONS_NOT_READY")],
                );
            }
            Err(refusal) => return refusal,
        }
    }
    let scope_id = store_id.to_string();
    let before = match inner.settings.list(tenant_id).await {
        Ok(values) => values
            .into_iter()
            .find(|held| {
                held.setting_key == KEY
                    && held.scope.known() == SettingScope::Store
                    && held.scope_id == scope_id
            })
            .map(|held| held.value),
        Err(error) => return settings_store_error_response(&error),
    };
    let value = SettingValue {
        setting_key: KEY.to_owned(),
        scope: Open::from_known(SettingScope::Store),
        scope_id: scope_id.clone(),
        value: serde_json::Value::Bool(on),
        update_time: inner.clock.now(),
        pack_country_code: None,
    };
    if let Err(error) = inner.settings.put(tenant_id, &value).await {
        return settings_store_error_response(&error);
    }
    let results = publish_settings_to(inner, tenant_id, &layout, &[store_id]).await;
    audit_action(
        &inner.audit,
        &inner.clock,
        &context,
        Some(tenant_id),
        if on {
            "permissions.enforce"
        } else {
            "permissions.pause"
        },
        "store",
        &scope_id,
        before.map(|value| serde_json::json!({ "value": value })),
        Some(serde_json::json!({ "value": on })),
    )
    .await;
    publish_results_response(&results)
}
