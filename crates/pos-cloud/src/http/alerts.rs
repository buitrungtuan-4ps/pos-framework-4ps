// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Operational alerts (`/admin/alerts`, ADR-0073): list, acknowledge and resolve.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{api_error, api_error_with_details};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::time::Timestamp;
use serde::Deserialize;

use crate::alerts::differ::DifferingReports;
use crate::alerts::missing::{GapsAcknowledged, MissingEvents};
use crate::alerts::{AlertKind, AlertRecord, AlertStore, AlertStoreError};
use crate::audit::AuditRecorder;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::http::Json;

// --- Operational alerts (`/admin/alerts`, ADR-0073, Track O2) -----------------------------------

#[derive(Clone)]
struct AlertState<Al, A, C> {
    alerts: Al,
    /// The days an `events_missing` alert is about, which its acknowledgement answers (ADR-0381).
    missing: Arc<dyn MissingEvents>,
    /// The days a `reports_differ` alert is about, answered the same way (ADR-0385).
    differing: Arc<dyn DifferingReports>,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
}

/// The console's view of a stored alert: the record with the kind/severity as their wire tokens and
/// the lifecycle instants as Unix ms.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
struct AlertView {
    id: String,
    #[schema(required = true)]
    tenant_id: Option<String>,
    /// The tenant's name, or `null` for a server-wide alert or a name that could not be read.
    #[schema(required = true)]
    tenant_name: Option<String>,
    /// The name of the store the alert is about (`store_id` in `detail`), or `null` as above.
    #[schema(required = true)]
    store_name: Option<String>,
    kind: &'static str,
    dedup_key: String,
    severity: &'static str,
    summary: String,
    detail: serde_json::Value,
    first_seen_at_ms: i64,
    last_seen_at_ms: i64,
    #[schema(required = true)]
    resolved_at_ms: Option<i64>,
    #[schema(required = true)]
    acknowledged_at_ms: Option<i64>,
}

impl AlertView {
    /// `record`, with the names `names` holds of what it is about, by id.
    fn of(record: AlertRecord, names: &BTreeMap<String, String>) -> Self {
        let [tenant, store] = subjects_of(&record);
        let name_of = |id: Option<String>| names.get(&id?).cloned();
        Self {
            id: record.id,
            tenant_id: record.tenant_id.map(|tenant| tenant.to_string()),
            tenant_name: name_of(tenant),
            store_name: name_of(store),
            kind: record.kind.as_str(),
            dedup_key: record.dedup_key,
            severity: record.severity.as_str(),
            summary: record.summary,
            detail: record.detail,
            first_seen_at_ms: record.first_seen_at.as_milliseconds_since_epoch(),
            last_seen_at_ms: record.last_seen_at.as_milliseconds_since_epoch(),
            resolved_at_ms: record
                .resolved_at
                .map(Timestamp::as_milliseconds_since_epoch),
            acknowledged_at_ms: record
                .acknowledged_at
                .map(Timestamp::as_milliseconds_since_epoch),
        }
    }
}

/// The tenant and the store an alert is about, where it is about one: ids as the registry writes them.
fn subjects_of(record: &AlertRecord) -> [Option<String>; 2] {
    let store = record.detail.get("store_id").and_then(|id| id.as_str());
    [
        record.tenant_id.map(|tenant| tenant.to_string()),
        store
            .filter(|id| !id.is_empty())
            .map(str::to_ascii_uppercase),
    ]
}

/// Whether the list returns recent history (active *and* resolved) rather than only the active alerts,
/// and how many rows at most.
#[derive(Debug, Clone, Deserialize)]
struct AlertListQuery {
    #[serde(default)]
    recent: bool,
    limit: Option<u32>,
}

/// The fleet-wide alert list, acknowledge, and resolve routes ([ADR-0073](../../../docs/adr/0073-alerting.md)).
/// Reads are behind [`ConsolePermission::Read`] (every console role); acknowledge and resolve are behind
/// [`ConsolePermission::ManageAlerts`] (Owner/Admin/Ops) and are audited.
pub fn alerts_router<Al, A, C>(
    alerts: Al,
    (missing, differing): (Arc<dyn MissingEvents>, Arc<dyn DifferingReports>),
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    Al: AlertStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/alerts", get(admin_list_alerts::<Al, A, C>))
        .route("/admin/alerts/{id}/ack", post(admin_ack_alert::<Al, A, C>))
        .route(
            "/admin/alerts/{id}/resolve",
            post(admin_resolve_alert::<Al, A, C>),
        )
        .with_state(AlertState {
            alerts,
            missing,
            differing,
            admin,
            clock,
            audit,
        })
}

/// Maps an alert-store failure to a retryable `503`, logging the detail rather than leaking it.
fn alert_error_response(error: &AlertStoreError) -> Response {
    tracing::error!(%error, "an alert store operation failed");
    api_error(ErrorStatus::Unavailable, "the alert service is unavailable")
}

#[utoipa::path(
    get,
    path = "/admin/alerts",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("recent" = Option<bool>, Query, description = "`true` for recent history, active and \
                                                      resolved, newest-seen first; absent or `false` \
                                                      for the active alerts only"),
        ("limit" = Option<u32>, Query, description = "With `recent`, the most alerts to return \
                                                    (default 200)"),
    ),
    responses(
        (status = 200, body = [AlertView], description = "The alerts, fleet-wide, as an array: each with `id`, \
                                      `tenant_id` (absent for a server-wide condition), the \
                                      `tenant_name` and `store_name` it is about, `kind`, \
                                      `dedup_key`, `severity` (`info`, `warning` or `critical`), \
                                      `summary`, `detail`, and the Unix-millisecond instants it was \
                                      first and last seen, acknowledged and resolved"),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The alert store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "operations",
)]
/// A super-admin (any console role) lists the fleet's alerts: the active set by default, or recent
/// history (active and resolved, newest-seen first, capped) with `?recent=true`.
async fn admin_list_alerts<Al, A, C>(
    State(state): State<AlertState<Al, A, C>>,
    headers: HeaderMap,
    Query(query): Query<AlertListQuery>,
) -> Response
where
    Al: AlertStore + Clone + Send + Sync + 'static,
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
    let result = if query.recent {
        state.alerts.list_recent(query.limit.unwrap_or(200)).await
    } else {
        state.alerts.list_active().await
    };
    match result {
        Ok(rows) => {
            let subjects: BTreeSet<String> = rows.iter().flat_map(subjects_of).flatten().collect();
            let subjects: Vec<String> = subjects.into_iter().collect();
            // A name is a comfort: without it the console shows the id, and the alert all the same.
            let names = state.alerts.names(&subjects).await.unwrap_or_else(|error| {
                tracing::warn!(%error, "the names of what the alerts are about could not be read");
                Vec::new()
            });
            let names = names.into_iter().collect();
            let views: Vec<AlertView> = rows
                .into_iter()
                .map(|record| AlertView::of(record, &names))
                .collect();
            (StatusCode::OK, Json(views)).into_response()
        }
        Err(error) => alert_error_response(&error),
    }
}

#[utoipa::path(
    post,
    path = "/admin/alerts/{id}/ack",
    extensions(("x-permission" = json!("console.alerts.manage"))),
    security(("session_cookie" = [])),
    params(
        ("id" = String, Path, description = "The alert's id"),
    ),
    request_body(
        content = AcknowledgeAlertRequest, description = "Needed for `events_missing` and `reports_differ` alone: the `reason`",
        content_type = "application/json",
    ),
    responses(
        (status = 204, description = "Acknowledged, and audited. Idempotent. An alert whose kind \
                                      does not clear by itself (`chain_broken`, `events_resent`) is \
                                      resolved by the same acknowledgement, and so is \
                                      `events_missing` and `reports_differ`, whose days then \
                                      raise it no more; the audit \
                                      entry says so"),
        (status = 400, description = "An `events_missing` or `reports_differ` alert without a \
                                      reason, or one longer than 280 characters", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.alerts.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The alert store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "operations",
)]
/// A super-admin holding `console.alerts.manage` acknowledges an alert (idempotent).
///
/// For events the store cannot send again (ADR-0381 decision 6) the reason is required and kept with the
/// days, which raise the alert no more.
///
/// For a kind that never [clears itself](crate::alerts::AlertKind::clears_itself) — a chain break,
/// which does not heal (ADR-0073 amendment 2026-10-31) — acknowledging is how it closes, so the same
/// action resolves it, and the audit entry records `resolved_at_ms` beside who did it and when.
async fn admin_ack_alert<Al, A, C>(
    State(state): State<AlertState<Al, A, C>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response
where
    Al: AlertStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageAlerts,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let now = state.clock.now();
    let active = match state.alerts.list_active().await {
        Ok(active) => active.into_iter().find(|alert| alert.id == id),
        Err(error) => return alert_error_response(&error),
    };
    let mut reason = None;
    if let Some(alert) = active
        .as_ref()
        .filter(|alert| needs_reason(alert.kind))
    {
        match acknowledge_days((&state.missing, &state.differing), alert, &body, now).await {
            Ok(given) => reason = Some(given),
            Err(refusal) => return refusal,
        }
    }
    // An unknown or already-resolved id closes nothing, so acknowledging it stays a plain idempotent write.
    let closes = reason.is_some() || active.is_some_and(|alert| !alert.kind.clears_itself());
    let mut outcome = state.alerts.acknowledge(&id, now).await;
    if closes && outcome.is_ok() {
        outcome = state.alerts.resolve(&id, now).await;
    }
    match outcome {
        Ok(()) => {
            let after = closes.then(|| {
                let mut after =
                    serde_json::json!({ "resolved_at_ms": now.as_milliseconds_since_epoch() });
                if let Some(reason) = reason {
                    after["reason"] = reason.into();
                }
                after
            });
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                None,
                "alert.acknowledge",
                "alert",
                &id,
                None,
                after,
            )
            .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => alert_error_response(&error),
    }
}

/// What an acknowledgement may say.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
struct AcknowledgeAlertRequest {
    /// Why the days an `events_missing` or `reports_differ` alert names stay as they are: one sentence, at most 280 characters.
    #[serde(default)]
    reason: String,
}

/// The longest reason, in characters: one sentence, as for the other differences a person answers.
const REASON_LIMIT: usize = 280;

/// Whether an alert is about days that a person answers with a reason, which is kept with them.
const fn needs_reason(kind: AlertKind) -> bool {
    matches!(kind, AlertKind::EventsMissing | AlertKind::ReportsDiffer)
}

/// Keeps the reason in `body` with the days `alert` names, and answers it.
async fn acknowledge_days(
    (missing, differing): (&Arc<dyn MissingEvents>, &Arc<dyn DifferingReports>),
    alert: &AlertRecord,
    body: &[u8],
    now: Timestamp,
) -> Result<String, Response> {
    let refused = |code| {
        api_error_with_details(
            ErrorStatus::InvalidArgument,
            "reason is required and must be at most 280 characters: one sentence saying why the \
             days the alert names stay as they are",
            &[("reason", code)],
        )
    };
    let request: AcknowledgeAlertRequest = serde_json::from_slice(body).unwrap_or_default();
    let reason = request.reason.trim();
    if reason.is_empty() {
        return Err(refused("REQUIRED"));
    }
    if reason.chars().count() > REASON_LIMIT {
        return Err(refused("TOO_LONG"));
    }
    let Some(tenant) = alert.tenant_id else {
        return Err(alert_error_response(&AlertStoreError::new(
            "an alert about a store names no tenant",
        )));
    };
    let said = GapsAcknowledged {
        tenant,
        store_id: alert.dedup_key.clone(),
        noticed_until_ms: alert.last_seen_at.as_milliseconds_since_epoch(),
        reason: reason.to_owned(),
        now_ms: now.as_milliseconds_since_epoch(),
    };
    let kept = if alert.kind == AlertKind::ReportsDiffer {
        differing.acknowledge(said).await
    } else {
        missing.acknowledge(said).await
    };
    match kept {
        Ok(_days) => Ok(reason.to_owned()),
        Err(error) => Err(alert_error_response(&AlertStoreError::new(error))),
    }
}

#[utoipa::path(
    post,
    path = "/admin/alerts/{id}/resolve",
    extensions(("x-permission" = json!("console.alerts.manage"))),
    security(("session_cookie" = [])),
    params(
        ("id" = String, Path, description = "The alert's id"),
    ),
    responses(
        (status = 204, description = "Resolved, and audited. Idempotent. A condition still present \
                                      opens again on the evaluator's next pass"),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.alerts.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The alert store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "operations",
)]
/// A super-admin holding `console.alerts.manage` resolves an alert by hand (idempotent — a condition
/// still firing reopens on the next evaluator tick).
async fn admin_resolve_alert<Al, A, C>(
    State(state): State<AlertState<Al, A, C>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response
where
    Al: AlertStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageAlerts,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    match state.alerts.resolve(&id, state.clock.now()).await {
        Ok(()) => {
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                None,
                "alert.resolve",
                "alert",
                &id,
                None,
                None,
            )
            .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => alert_error_response(&error),
    }
}
