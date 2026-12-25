// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /admin/settings/store-countries`: the country each of a tenant's stores has published, the
//! one a country value reaches it by
//! ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 3), so the console can say which stores a value written for a country reaches before
//! it is written.

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use serde::{Deserialize, Serialize};

use super::SettingsState;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::Json;
use crate::registry::RegistryStore;
use crate::store_groups::StoreGroupStore;

/// The tenant whose stores to read.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct StoreCountriesQuery {
    tenant_id: String,
}

/// One store and the country its published `locale` names.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct StoreCountry {
    store_id: String,
    /// The ISO 3166-1 alpha-2 code, in capitals; absent for a store that has published no locale,
    /// which no country value reaches.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, example = "VN")]
    country_code: Option<String>,
}

/// Each of the tenant's stores and its published country.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct StoreCountries {
    /// One per store of the tenant, in the registry's order.
    stores: Vec<StoreCountry>,
}

#[utoipa::path(
    get,
    path = "/admin/settings/store-countries",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.data.read"))),
    params(("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)")),
    responses(
        (status = 200, body = StoreCountries, description = "Each store of the tenant and the country \
                                      its published locale names, absent where it names none"),
        (status = 400, description = "tenant_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry, the store groups or the config tree is \
                                      unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `GET /admin/settings/store-countries` — the country each store a country value would reach by.
pub(super) async fn admin_store_countries<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<StoreCountriesQuery>,
) -> Response
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await
    {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let layout = match state.layout(tenant_id).await {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let stores = layout
        .stores
        .iter()
        .map(|store| StoreCountry {
            store_id: store.store_id.to_string(),
            country_code: layout
                .placement(store.store_id)
                .and_then(|placement| placement.country_code)
                .map(|country| country.as_str().to_owned()),
        })
        .collect();
    (StatusCode::OK, Json(StoreCountries { stores })).into_response()
}
