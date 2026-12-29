// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/config/retention`: how long a store keeps what it holds, read as the store runs it. It is written as the
//! setting `retention.event_log_days` (ADR-0374).

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use serde::Deserialize;

use super::{ConfigChannelsState, ConfigNodeQuery};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::{Json, config_store_error_response};
use pos_proto::retention::PublishedRetention;

/// A `PUT /admin/config/retention` body: how many days a store's edge keeps a synced event
/// (ADR-0145).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct PublishRetentionRequest {
    tenant_id: String,
    store_id: String,
    #[expect(
        dead_code,
        reason = "the body is described and still parsed, and the figure is written on Settings \
                  (ADR-0374)"
    )]
    event_log_days: u32,
}

#[utoipa::path(
    get,
    path = "/admin/config/retention",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The store's tenant (a 26-character ULID)"),
        ("store_id" = String, Query, description = "The store (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = Option<PublishedRetention>, description = "The store's `retention` node as the store runs it — how many days its edge keeps a synced event — \
                                      composed from all four layers, or `null` when it has none (the edge then keeps 90 days)"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The configuration store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// A super-admin reads a store's current `retention` node, or `null` (the edge then keeps 90 days).
pub(super) async fn admin_read_retention<Cfg, A, C>(
    State(state): State<ConfigChannelsState<Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<ConfigNodeQuery>,
) -> Response
where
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
    let (tenant_id, store_id) = match parse_ulid_fields([
        ("tenant_id", &query.tenant_id),
        ("store_id", &query.store_id),
    ]) {
        Ok([tenant_id, store_id]) => (TenantId::new(tenant_id), StoreId::new(store_id)),
        Err(refusal) => return refusal,
    };
    // The value is a setting, which the shared node read leaves out of what it answers.
    let field = (PublishedRetention::NODE, "event_log_days");
    let running = state
        .config_trees
        .running_field(tenant_id, &[store_id], field)
        .await;
    match running {
        Ok(running) => {
            let days = running.into_iter().find_map(|(_, days)| days?.as_u64());
            let node = days.map(|days| PublishedRetention {
                event_log_days: Some(days),
            });
            (StatusCode::OK, Json(node)).into_response()
        }
        Err(error) => config_store_error_response(&error),
    }
}

#[utoipa::path(
    put,
    path = "/admin/config/retention",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    request_body(
        content = PublishRetentionRequest, description = "`tenant_id` and `store_id`, then `event_log_days`, how many days the store's edge keeps an event once synced, from 30 to 3650 (ADR-0145)",
        content_type = "application/json",
    ),
    responses(
        (status = 400, description = "tenant_id or store_id is not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "Always: the value is the setting retention.event_log_days, written with \
                                      PUT /admin/settings and edited in the Settings area (ADR-0374). \
                                      Nothing is written", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// Writes nothing, and says where the value is written: how long a store keeps its events is the setting
/// `retention.event_log_days` (ADR-0374). The route stays until its removal is decided.
pub(super) async fn admin_publish_retention<Cfg, A, C>(
    State(state): State<ConfigChannelsState<Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<PublishRetentionRequest>,
) -> Response
where
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        return denied;
    }
    if let Err(refusal) = parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &request.store_id),
    ]) {
        return refusal;
    }
    api_error_with_details(
        ErrorStatus::FailedPrecondition,
        "how long a store keeps its events is a setting now: set retention.event_log_days in the \
         Settings area, for every store or for one",
        &[("event_log_days", "WRITTEN_ON_SETTINGS")],
    )
}
