// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /sync/stores/{store_id}/reconcile/days`: a store's totals per business day against the cloud's
//! ([ADR-0381](../../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)).

use std::collections::BTreeSet;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields, service_unavailable};
use pos_proto::ErrorStatus;
use pos_proto::chain::ChainHash;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use serde::Deserialize;

use super::Json;
use super::reconcile::{ReconcileState, record_run};
use crate::auth::apikey::{ApiKeyStore, Scope};
use crate::auth::bearer::{authenticate, require_scope, require_store};
use crate::reconcile::{
    DayComparison, DayStore, ReconcileError, ReconcileRunStore, StoreDay, compare_days,
};

/// The most business days one comparison carries.
const MAX_COMPARED_DAYS: usize = 100;

/// What a store counted, per business day.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(crate) struct StoreDaysRequest {
    /// The store's newest business days but the current one, each once.
    days: Vec<StoreDayBody>,
    /// How many events the store has sent again, once it has sent all it can of what the cloud asked for: a
    /// day still short is then kept and raises the alert. Absent when it asks first.
    #[serde(default)]
    resent: Option<u32>,
}

/// One business day of a store's log: a count and where it ends, never an event.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct StoreDayBody {
    /// `YYYY-MM-DD`.
    business_date: String,
    /// How many events the store committed for the day.
    events: u32,
    /// The last of them (a ULID).
    last_event_id: String,
    /// That event's chain hash, in hex.
    last_hash: String,
}

/// The business days whose events the store has to name.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct StoreDaysResponse {
    /// `YYYY-MM-DD`, newest first.
    differing: Vec<String>,
}

fn refused(message: &'static str, reason: &'static str) -> Response {
    api_error_with_details(ErrorStatus::InvalidArgument, message, &[("days", reason)])
}

/// The days a request names, each once.
#[expect(
    clippy::result_large_err,
    reason = "the error is the response the handler answers"
)]
fn days_of(request: &StoreDaysRequest) -> Result<Vec<StoreDay>, Response> {
    if request.days.len() > MAX_COMPARED_DAYS {
        return Err(refused("at most 100 days are compared at once", "TOO_MANY"));
    }
    let mut seen = BTreeSet::new();
    request
        .days
        .iter()
        .map(|day| {
            let business_date = day
                .business_date
                .parse()
                .map_err(|_| refused("a business date is not a date", "INVALID_VALUE"))?;
            if !seen.insert(business_date) {
                return Err(refused("a business date is named twice", "DUPLICATE"));
            }
            Ok(StoreDay {
                business_date,
                events: day.events,
                last_event_id: day
                    .last_event_id
                    .parse()
                    .map_err(|_| refused("an event id is not a ULID", "NOT_A_ULID"))?,
                last_hash: ChainHash::from_hex(&day.last_hash),
            })
        })
        .collect()
}

#[utoipa::path(
    post,
    path = "/sync/stores/{store_id}/reconcile/days",
    security(("device_credential" = ["read_config"])),
    params(
        ("store_id" = String, Path, description = "The store, a ULID. It must be the credential's own"),
    ),
    request_body(
        content = StoreDaysRequest, description = "`days`: at most 100 business days, each with its count of events and its last \
                       event's id and chain hash; `resent`: once it has sent again all it can, how \
                       many events that was (ADR-0381)",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = StoreDaysResponse, description = "`differing`: the days the cloud holds another count or another last \
                                      event of, newest first. A day in an archived month is not compared"),
        (status = 400, description = "store_id or an event id is not a ULID, a date is not a date or is named \
                                      twice, or there are more than 100 days", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one the cloud does not accept: one answer for every \
                                      credential problem", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential lacks the `read_config` scope, or belongs to another \
                                      store", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests to the store sync surface: `Retry-After` says when \
                                      to try again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The credential store, or the reconciliation store, is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "events",
)]
/// Compares a store's days with the cloud's, records the run, and answers the days that differ. The
/// credential and the store it is bound to are checked as for the id diff beside it.
pub(crate) async fn store_reconcile_days<Rec, A, C, K>(
    State(state): State<ReconcileState<Rec, A, C, K>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Json(request): Json<StoreDaysRequest>,
) -> Response
where
    Rec: DayStore + ReconcileRunStore + Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    K: ApiKeyStore + Clone + Send + Sync + 'static,
{
    let grant = match authenticate(&state.keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::ReadConfig) {
        return forbidden.into_response();
    }
    let store_id = match parse_ulid_fields([("store_id", &store_id)]) {
        Ok([store_id]) => StoreId::new(store_id),
        Err(refusal) => return refusal,
    };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }
    let days = match days_of(&request) {
        Ok(days) => days,
        Err(refusal) => return refusal,
    };
    match compare(
        &state,
        grant.tenant(),
        store_id,
        &days,
        request.resent.is_some(),
    )
    .await
    {
        Ok(found) => {
            let offered = days
                .iter()
                .map(|day| day.events)
                .fold(0, u32::saturating_add);
            let missing = found
                .gaps
                .iter()
                .map(|gap| gap.store_events.saturating_sub(gap.cloud_events))
                .fold(0, u32::saturating_add);
            let counts = (offered, missing, request.resent.unwrap_or(0));
            record_run(&state, grant.tenant(), store_id, counts).await;
            let differing = found.differing.iter().map(ToString::to_string).collect();
            (StatusCode::OK, Json(StoreDaysResponse { differing })).into_response()
        }
        Err(error) => {
            tracing::error!(%error, "comparing a store's days failed");
            service_unavailable("reconciliation")
        }
    }
}

async fn compare<Rec, A, C, K>(
    state: &ReconcileState<Rec, A, C, K>,
    tenant: TenantId,
    store: StoreId,
    days: &[StoreDay],
    resent: bool,
) -> Result<DayComparison, ReconcileError>
where
    Rec: DayStore,
    C: ClockSource,
{
    let held = state.store.held_days(tenant, store, days).await?;
    let found = compare_days(days, &held);
    if resent && !found.gaps.is_empty() {
        tracing::warn!(%store, days = found.gaps.len(), "the cloud is short of events the store cannot send again");
    }
    let now = state.clock.now();
    state
        .store
        .settle_gaps(tenant, store, &found, resent, now)
        .await?;
    Ok(found)
}
