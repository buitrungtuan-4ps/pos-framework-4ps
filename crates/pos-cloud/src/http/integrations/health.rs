// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /admin/integrations/health` and `POST /admin/integrations/connections/{connection_id}/test`
//! ([ADR-0270](../../../../../docs/adr/0270-each-integration-shows-its-health-and-can-be-tested.md)).
//!
//! The health read answers each of a tenant's connections with its status, its newest run and its
//! short log, from [`crate::integration_runs`]. The test checks what the cloud holds for one
//! connection and whether it can reach the vendor's address, and records the outcome as a run. It
//! never signs in: one request, with no credential, to the provider's URL setting, through the
//! same SSRF-vetted client the webhook sender uses. A secret is opened to prove it opens, then
//! dropped; nothing the test reads is returned or logged but the connection's id.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::integrations::SettingValue;

use super::connections::connection_error_response;
use crate::audit::AuditRecorder;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::auth::rate_limit::SlidingRateLimiter;
use crate::connections::{Connection, ConnectionStore, SealedFor};
use crate::http::{Json, RegistryTenantQuery, not_found, too_many_requests};
use crate::integration_runs::{
    ConnectionHealth, IntegrationRun, IntegrationRuns, RunFuture, RunKind, RunReason, health_of,
    not_configured,
};

/// Tests one connection may be given in a minute.
const TESTS_PER_CONNECTION_PER_MINUTE: usize = 5;

/// How long the reachability request may take before the vendor counts as unreachable.
const REACH_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(8);

/// Whether a vendor's address answers at all. A seam, so the routes are tested without a network.
pub trait Reach: Send + Sync {
    /// `true` when `url` answered with any HTTP status; `false` when the address check, DNS, TLS
    /// or the connection refused it, or it took too long.
    fn reach<'a>(&'a self, url: &'a str) -> RunFuture<'a, bool>;
}

/// The real reach: one GET, no credential, a tiny body, through the SSRF-vetted client.
#[derive(Clone)]
pub struct HttpsReach(crate::outbound::HttpsGet);

impl HttpsReach {
    /// A reach over the tree's rustls stack.
    #[must_use]
    pub fn new() -> Self {
        Self(crate::outbound::HttpsGet::new())
    }
}

impl core::fmt::Debug for HttpsReach {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("HttpsReach")
    }
}

impl Default for HttpsReach {
    fn default() -> Self {
        Self::new()
    }
}

impl Reach for HttpsReach {
    fn reach<'a>(&'a self, url: &'a str) -> RunFuture<'a, bool> {
        Box::pin(async move {
            let answered =
                tokio::time::timeout(REACH_TIMEOUT, self.0.get_once(url, &[], 1_024, "vendor"));
            matches!(answered.await, Ok(Ok(_)))
        })
    }
}

/// What the health and test routes share.
#[derive(Clone)]
pub(super) struct HealthState<S, A, C> {
    connections: S,
    runs: Arc<dyn IntegrationRuns>,
    providers: Arc<pos_providers::Registry>,
    keys: Option<crate::keys::Keys>,
    reach: Arc<dyn Reach>,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
    limiter: SlidingRateLimiter,
}

/// The health read and the test, for the console.
pub fn integration_health_router<S, A, C>(
    connections: S,
    runs: Arc<dyn IntegrationRuns>,
    providers: Arc<pos_providers::Registry>,
    keys: Option<crate::keys::Keys>,
    reach: Arc<dyn Reach>,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    S: ConnectionStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/integrations/health",
            get(admin_integration_health::<S, A, C>),
        )
        .route(
            "/admin/integrations/connections/{connection_id}/test",
            post(admin_test_connection::<S, A, C>),
        )
        .with_state(HealthState {
            connections,
            runs,
            providers,
            keys,
            reach,
            admin,
            clock,
            audit,
            limiter: SlidingRateLimiter::new(TESTS_PER_CONNECTION_PER_MINUTE, 60),
        })
}

#[utoipa::path(
    get,
    path = "/admin/integrations/health",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.data.read"))),
    params(("tenant_id" = String, Query, description = "The tenant whose connections to read (a 26-character ULID)")),
    responses(
        (status = 200, body = [ConnectionHealth], description = "Each of the tenant's connections, in id order, with its status \
                                      (OK, ERROR, NOT_CONFIGURED or NOT_RUN), the reason, its newest \
                                      and newest OK run times, and its newest runs. Never a setting's \
                                      value, a secret or a vendor's body"),
        (status = 400, description = "tenant_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The connection or run store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "integrations",
)]
/// A console user reads whether each of a tenant's connections works.
pub(super) async fn admin_integration_health<S, A, C>(
    State(state): State<HealthState<S, A, C>>,
    headers: HeaderMap,
    Query(query): Query<RegistryTenantQuery>,
) -> Response
where
    S: ConnectionStore + Clone + Send + Sync + 'static,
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
    let connections = match state.connections.list(tenant_id).await {
        Ok(rows) => rows,
        Err(error) => return connection_error_response(&error),
    };
    let runs = match state.runs.list(tenant_id).await {
        Ok(runs) => runs,
        Err(error) => {
            tracing::error!(%error, "the integration run store failed");
            return pos_cloud_api::response::service_unavailable("integration runs");
        }
    };
    let health: Vec<ConnectionHealth> = connections
        .iter()
        .map(|row| health_of(&row.record, &state.providers, &runs))
        .collect();
    (StatusCode::OK, Json(health)).into_response()
}

#[utoipa::path(
    post,
    path = "/admin/integrations/connections/{connection_id}/test",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.integrations.manage"))),
    params(
        ("connection_id" = String, Path, description = "The connection's 26-character ULID"),
        ("tenant_id" = String, Query, description = "The tenant that owns it (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = IntegrationRun, description = "The test's run, already recorded: OK, or ERROR with its reason"),
        (status = 400, description = "tenant_id or connection_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.integrations.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no connection with that id", body = crate::openapi_admin::ErrorResponse),
        (status = 429, description = "This connection was tested five times in the last minute", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The connection store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "integrations",
)]
/// A console user tests one connection: "Thử kết nối".
pub(super) async fn admin_test_connection<S, A, C>(
    State(state): State<HealthState<S, A, C>>,
    headers: HeaderMap,
    Path(connection_id): Path<String>,
    Query(query): Query<RegistryTenantQuery>,
) -> Response
where
    S: ConnectionStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageIntegrations,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, connection_id) = match parse_ulid_fields([
        ("tenant_id", &query.tenant_id),
        ("connection_id", &connection_id),
    ]) {
        Ok([tenant_id, connection_id]) => (TenantId::new(tenant_id), connection_id.to_string()),
        Err(refusal) => return refusal,
    };
    let connection = match state.connections.get(tenant_id, &connection_id).await {
        Ok(Some(row)) => row.record,
        Ok(None) => return not_found("connection"),
        Err(error) => return connection_error_response(&error),
    };
    if let Err(retry) = state
        .limiter
        .check_and_record(core::slice::from_ref(&connection_id), state.clock.now())
    {
        return too_many_requests("this connection was tested too often", retry);
    }
    let reason = test_reason(&state, tenant_id, &connection).await;
    let now = state.clock.now().as_milliseconds_since_epoch();
    let run = match reason {
        None => IntegrationRun::ok(&connection_id, now, RunKind::Test),
        Some(reason) => {
            tracing::warn!(%connection_id, reason = reason.token(), "a connection test failed");
            IntegrationRun::failed(&connection_id, now, RunKind::Test, reason)
        }
    };
    state.runs.record(tenant_id, run.clone()).await;
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "integrations.connection.test",
        "connection",
        &connection_id,
        serde_json::to_value(&run).ok(),
        None,
    )
    .await;
    (StatusCode::OK, Json(run)).into_response()
}

/// Why `connection` fails its test, or `None` when it passes: configured, every secret opens, and
/// each URL setting answers.
async fn test_reason<S, A, C>(
    state: &HealthState<S, A, C>,
    tenant_id: TenantId,
    connection: &Connection,
) -> Option<RunReason> {
    if let Some(reason) = not_configured(connection, &state.providers) {
        return Some(reason);
    }
    if !connection.sealed_secrets.is_empty() && !secrets_open(state, tenant_id, connection).await {
        return Some(RunReason::SecretUnreadable);
    }
    let sandbox = state
        .providers
        .get(&connection.provider_id)
        .is_some_and(|provider| provider.sandbox);
    if sandbox {
        return None;
    }
    for url in url_settings(connection, &state.providers) {
        if !state.reach.reach(&url).await {
            return Some(RunReason::Unreachable);
        }
    }
    None
}

/// Whether every sealed secret of `connection` opens under the tenant's key. Each opened value is
/// dropped at once, zeroised.
async fn secrets_open<S, A, C>(
    state: &HealthState<S, A, C>,
    tenant_id: TenantId,
    connection: &Connection,
) -> bool {
    let Some(keys) = &state.keys else {
        return false;
    };
    let Ok(sealer) = keys.for_tenant(tenant_id).await else {
        return false;
    };
    connection.sealed_secrets.iter().all(|(field_key, sealed)| {
        sealer
            .open(
                SealedFor {
                    tenant_id,
                    connection_id: &connection.connection_id,
                    field_key,
                },
                sealed,
            )
            .is_ok()
    })
}

/// The values of `connection`'s URL settings, in the provider's field order.
fn url_settings(connection: &Connection, providers: &pos_providers::Registry) -> Vec<String> {
    let Some(provider) = providers.get(&connection.provider_id) else {
        return Vec::new();
    };
    provider
        .fields
        .iter()
        .filter(|field| matches!(field.kind, pos_providers::FieldKind::Url))
        .filter_map(|field| match connection.settings.get(field.key) {
            Some(SettingValue::Text(url)) if !url.trim().is_empty() => Some(url.clone()),
            _ => None,
        })
        .collect()
}
