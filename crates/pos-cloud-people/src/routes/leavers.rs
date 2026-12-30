// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /admin/people/leavers`: how many archived people a period would mask, read before
//! `people.archived_kept_days` is saved ([ADR-0362](../../../../docs/adr/0362-what-is-kept-of-a-person-who-has-left.md)
//! decision 3).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::{api_error, api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::archived_people::ARCHIVED_KEPT_DAYS;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use serde::{Deserialize, Serialize};

use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::leavers::Leavers;

/// What the count reads: the people, and the session guard's stores.
#[derive(Clone)]
struct LeaversState<A, C> {
    leavers: Arc<dyn Leavers>,
    admin: A,
    clock: C,
}

/// The tenant, and the period being considered.
#[derive(Debug, Clone, Deserialize)]
struct LeaversQuery {
    tenant_id: String,
    archived_kept_days: String,
}

/// How many people a period would mask. A number, and nobody's name.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct LeaversToMask {
    /// The period asked about, in days.
    archived_kept_days: u32,
    /// How many people were archived for longer than that and are not masked yet.
    would_mask: u64,
}

/// Builds the sub-router of the one read above. Behind [`ConsolePermission::ManageSubjects`], as writing
/// the setting is.
pub fn leavers_router<A, C>(leavers: Arc<dyn Leavers>, admin: A, clock: C) -> Router
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/people/leavers", get(admin_count_leavers::<A, C>))
        .with_state(LeaversState {
            leavers,
            admin,
            clock,
        })
}

#[utoipa::path(
    get,
    path = "/admin/people/leavers",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.subjects.manage"))),
    params(
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
        ("archived_kept_days" = u32, Query, description = "The period to count for, 1 to 36500 days"),
    ),
    responses(
        (status = 200, body = LeaversToMask, description = "`would_mask`: how many people were archived more than \
                                      `archived_kept_days` days ago and are not masked yet, which is \
                                      whom the daily sweep would mask if `people.archived_kept_days` \
                                      were set to it. Nobody is named and nothing is written"),
        (status = 400, description = "tenant_id is absent or not a ULID, or archived_kept_days is \
                                      absent or not a whole number in range", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.subjects.manage, which only an owner \
                                      holds", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// How many archived people a period would mask now.
async fn admin_count_leavers<A, C>(
    State(state): State<LeaversState<A, C>>,
    headers: HeaderMap,
    Query(query): Query<LeaversQuery>,
) -> Response
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageSubjects,
    )
    .await
    {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let days = query.archived_kept_days.parse::<u32>();
    let Some(archived_kept_days) = days
        .ok()
        .filter(|days| *days > 0 && ARCHIVED_KEPT_DAYS.contains(&i64::from(*days)))
    else {
        return api_error_with_details(
            ErrorStatus::InvalidArgument,
            "archived_kept_days must be a whole number from 1 to 36500",
            &[("archived_kept_days", "OUT_OF_RANGE")],
        );
    };
    match state
        .leavers
        .would_mask(tenant_id, archived_kept_days)
        .await
    {
        Ok(would_mask) => (
            StatusCode::OK,
            Json(LeaversToMask {
                archived_kept_days,
                would_mask,
            }),
        )
            .into_response(),
        Err(error) => {
            tracing::error!(%error, "counting archived people failed");
            api_error(
                ErrorStatus::Unavailable,
                "the people service is unavailable",
            )
        }
    }
}
