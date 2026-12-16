// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /admin/access-review`: who holds which console permission, and whether each account is
//! still used
//! ([ADR-0285](../../../../../docs/adr/0285-the-console-exports-an-access-review.md)).
//!
//! Everything is derived from records that already exist: each role's grants from the fixed
//! catalogue, the last sign-in from the TOTP step each admin last used, the last change from the
//! audit trail. No permission is added and no new record of anyone's activity is kept. The report
//! names console admins, which is personal data, so it is never logged, and each export is audited
//! as `access_review.export`.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::audit::{AuditRecorder, AuditSink};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_proto::determinism::ClockSource;
use serde::{Deserialize, Serialize};

use super::audit::AuditReadState;
use crate::audit::{AuditQuery, AuditStore};
use crate::auth::admin::{AdminInvite, AdminStore, AdminUser};
use crate::auth::console_rbac::{ConsolePermission, role_grants};
use crate::http::Json;

/// How long one TOTP step is, in seconds (RFC 6238 as the console uses it).
const TOTP_STEP_SECS: u64 = 30;

/// One console admin in the review.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(in crate::http) struct AccessReviewAdmin {
    admin_id: String,
    name: String,
    email: String,
    /// `owner`, `admin`, `ops` or `viewer`.
    role: &'static str,
    /// `active` or `suspended`.
    status: &'static str,
    /// The console permissions the role grants, as permission ids.
    permissions: Vec<&'static str>,
    /// When the admin last signed in with password and TOTP (Unix ms), or absent if never. A
    /// sign-in by recovery code does not move it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_sign_in_time: Option<i64>,
    /// When the admin's newest recorded console change was (Unix ms), or absent if none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_change_time: Option<i64>,
}

/// One pending invitation in the review.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(in crate::http) struct AccessReviewInvite {
    email: String,
    role: &'static str,
}

/// One permission of the catalogue.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(in crate::http) struct AccessReviewPermission {
    id: &'static str,
    description: &'static str,
}

/// The whole review.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(in crate::http) struct AccessReview {
    /// When the review was drawn (Unix ms).
    generated_time: i64,
    admins: Vec<AccessReviewAdmin>,
    invitations: Vec<AccessReviewInvite>,
    permissions: Vec<AccessReviewPermission>,
}

/// The review's shape on the query string.
#[derive(Debug, Default, Deserialize)]
pub(in crate::http) struct AccessReviewQuery {
    /// `csv` for a file; absent for JSON.
    #[serde(default)]
    format: Option<String>,
}

#[utoipa::path(
    get,
    path = "/admin/access-review",
    extensions(("x-permission" = json!("console.admins.invite"))),
    security(("session_cookie" = [])),
    params(
        ("format" = Option<String>, Query, description = "`csv` for a dated file; absent for JSON"),
    ),
    responses(
        (status = 200, body = AccessReview, description = "Each admin's role, the permissions it \
                                      grants, last sign-in and last recorded change; the pending \
                                      invitations; and the permission catalogue. With \
                                      `format=csv`, the same as `text/csv`, a column per \
                                      permission. Each export is audited as `access_review.export`"),
        (status = 400, description = "format is not `csv`", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.admins.invite", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The admin or audit store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "auth",
)]
/// The access review (ADR-0285), for an owner or admin.
pub(in crate::http) async fn admin_access_review<Au, A, C>(
    State(state): State<AuditReadState<Au, A, C>>,
    headers: HeaderMap,
    Query(query): Query<AccessReviewQuery>,
) -> Response
where
    Au: AuditStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::InviteAdmins,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let csv = match query.format.as_deref() {
        None => false,
        Some("csv") => true,
        Some(_) => {
            return pos_cloud_api::response::api_error(
                pos_proto::ErrorStatus::InvalidArgument,
                "format must be csv, or absent for JSON",
            );
        }
    };
    let now = state.clock.now();
    let Ok(review) = draw(&state, now).await else {
        return pos_cloud_api::response::service_unavailable("the access review cannot be read");
    };
    // The export is evidence for the ISMS, so it is itself on the trail: who drew it, and how many
    // people it named. Never the names.
    let recorder: Arc<dyn AuditRecorder> = Arc::new(AuditSink::new(state.audit.clone()));
    audit_action(
        &recorder,
        &state.clock,
        &context,
        None,
        "access_review.export",
        "access_review",
        if csv { "csv" } else { "json" },
        None,
        Some(serde_json::json!({
            "admins": review.admins.len(),
            "invitations": review.invitations.len(),
        })),
    )
    .await;
    if csv {
        return csv_response(&review);
    }
    (StatusCode::OK, Json(review)).into_response()
}

/// Reads the roster, each admin's last sign-in and last change, and the pending invitations.
async fn draw<Au, A, C>(
    state: &AuditReadState<Au, A, C>,
    now: pos_proto::Timestamp,
) -> Result<AccessReview, ()>
where
    Au: AuditStore,
    A: AdminStore,
{
    let users = state.admin.list_admin_users().await.map_err(|error| {
        tracing::error!(%error, "the access review could not read the roster");
    })?;
    let mut admins = Vec::with_capacity(users.len());
    for user in users {
        admins.push(admin_row(state, user).await?);
    }
    let invitations = state
        .admin
        .list_pending_invites(now)
        .await
        .map_err(|error| tracing::error!(%error, "the access review could not read invitations"))?
        .into_iter()
        .map(|invite: AdminInvite| AccessReviewInvite {
            email: invite.email,
            role: invite.role.as_token(),
        })
        .collect();
    Ok(AccessReview {
        generated_time: now.as_milliseconds_since_epoch(),
        admins,
        invitations,
        permissions: ConsolePermission::ALL
            .iter()
            .map(|permission| AccessReviewPermission {
                id: permission.meta().id,
                description: permission.meta().description,
            })
            .collect(),
    })
}

async fn admin_row<Au, A, C>(
    state: &AuditReadState<Au, A, C>,
    user: AdminUser,
) -> Result<AccessReviewAdmin, ()>
where
    Au: AuditStore,
    A: AdminStore,
{
    let login = state
        .admin
        .find_admin_login_by_email(&user.email)
        .await
        .map_err(|error| tracing::error!(%error, "the access review could not read a sign-in"))?;
    let last_sign_in_time = login
        .and_then(|login| login.credential.last_used_totp_step)
        .and_then(|step| i64::try_from(step.saturating_mul(TOTP_STEP_SECS * 1000)).ok());
    let filter = AuditQuery {
        actor_admin_id: Some(user.id.clone()),
        ..AuditQuery::default()
    };
    let last_change_time = state
        .audit
        .query(&filter, 1)
        .await
        .map_err(|error| tracing::error!(%error, "the access review could not read the trail"))?
        .first()
        .map(|entry| entry.at.as_milliseconds_since_epoch());
    Ok(AccessReviewAdmin {
        permissions: ConsolePermission::ALL
            .iter()
            .filter(|permission| role_grants(user.role, **permission))
            .map(|permission| permission.meta().id)
            .collect(),
        role: user.role.as_token(),
        status: user.status.as_token(),
        admin_id: user.id,
        name: user.name,
        email: user.email,
        last_sign_in_time,
        last_change_time,
    })
}

/// A cell a spreadsheet will not run as a formula, quoted for CSV.
fn cell(value: &str) -> String {
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

/// Unix ms as an ISO 8601 UTC instant for the file (`2026-12-16T09:30:00Z`), or empty.
fn instant(ms: Option<i64>) -> String {
    ms.map(|ms| {
        let in_day = ms.div_euclid(1000).rem_euclid(86_400);
        format!(
            "{}T{:02}:{:02}:{:02}Z",
            crate::einvoice::corrections::utc_date(ms),
            in_day / 3600,
            (in_day % 3600) / 60,
            in_day % 60
        )
    })
    .unwrap_or_default()
}

/// The review as CSV: a header, one row per admin, one per invitation, a column per permission.
pub(in crate::http) fn csv_body(review: &AccessReview) -> String {
    let mut header = vec![
        "kind",
        "admin_id",
        "name",
        "email",
        "role",
        "status",
        "last_sign_in_time",
        "last_change_time",
    ]
    .into_iter()
    .map(cell)
    .collect::<Vec<_>>();
    header.extend(
        review
            .permissions
            .iter()
            .map(|permission| cell(permission.id)),
    );
    let mut lines = vec![header.join(",")];
    for admin in &review.admins {
        let mut row = vec![
            cell("admin"),
            cell(&admin.admin_id),
            cell(&admin.name),
            cell(&admin.email),
            cell(admin.role),
            cell(admin.status),
            cell(&instant(admin.last_sign_in_time)),
            cell(&instant(admin.last_change_time)),
        ];
        row.extend(review.permissions.iter().map(|permission| {
            cell(if admin.permissions.contains(&permission.id) {
                "x"
            } else {
                ""
            })
        }));
        lines.push(row.join(","));
    }
    for invite in &review.invitations {
        let mut row = vec![
            cell("invitation"),
            cell(""),
            cell(""),
            cell(&invite.email),
            cell(invite.role),
            cell("pending"),
            cell(""),
            cell(""),
        ];
        row.extend(review.permissions.iter().map(|_| cell("")));
        lines.push(row.join(","));
    }
    let mut body = lines.join("\r\n");
    body.push_str("\r\n");
    body
}

fn csv_response(review: &AccessReview) -> Response {
    let date = instant(Some(review.generated_time));
    let day = date.get(..10).unwrap_or("today");
    let disposition = format!("attachment; filename=\"access-review-{day}.csv\"");
    let mut response = (StatusCode::OK, csv_body(review)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::{
        AccessReview, AccessReviewAdmin, AccessReviewInvite, AccessReviewPermission, cell, csv_body,
    };

    #[test]
    fn a_cell_that_starts_like_a_formula_is_neutralised() {
        assert_eq!(cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(cell("+1"), "\"'+1\"");
        assert_eq!(cell("@cmd"), "\"'@cmd\"");
        assert_eq!(cell("Alex"), "\"Alex\"");
    }

    #[test]
    fn the_csv_has_a_column_per_permission_and_a_row_per_person() {
        let review = AccessReview {
            generated_time: 1_797_465_599_000,
            admins: vec![AccessReviewAdmin {
                admin_id: "01ADMIN".into(),
                name: "Test Owner".into(),
                email: "owner@example.test".into(),
                role: "owner",
                status: "active",
                permissions: vec!["console.admins.invite"],
                last_sign_in_time: Some(1_797_465_000_000),
                last_change_time: None,
            }],
            invitations: vec![AccessReviewInvite {
                email: "new@example.test".into(),
                role: "viewer",
            }],
            permissions: vec![
                AccessReviewPermission {
                    id: "console.admins.invite",
                    description: "",
                },
                AccessReviewPermission {
                    id: "console.admins.manage",
                    description: "",
                },
            ],
        };
        let body = csv_body(&review);
        let lines: Vec<&str> = body.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].ends_with("\"console.admins.invite\",\"console.admins.manage\""));
        assert!(lines[1].starts_with(
            "\"admin\",\"01ADMIN\",\"Test Owner\",\"owner@example.test\",\"owner\",\"active\""
        ));
        assert!(lines[1].ends_with("\"x\",\"\""), "{}", lines[1]);
        assert!(
            lines[1].contains("\"2026-12-16T23:50:00Z\""),
            "{}",
            lines[1]
        );
        assert!(
            lines[2].starts_with(
                "\"invitation\",\"\",\"\",\"new@example.test\",\"viewer\",\"pending\""
            )
        );
    }
}
