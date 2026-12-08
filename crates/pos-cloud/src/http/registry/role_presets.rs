// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/role-presets`: the role presets a tenant lacks, added as ordinary roles
//! ([ADR-0266](../../../../docs/adr/0266-new-stores-enforce-each-persons-permissions-and-roles-start-from-presets.md)).

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{parse_ulid_fields, service_unavailable};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use serde::{Deserialize, Serialize};

use super::{RegistryState, registry_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::http::{Json, not_found};
use crate::registry::RegistryStore;

/// A `POST /admin/role-presets` body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct AddRolePresetsRequest {
    /// The tenant to add the presets to (a 26-character ULID).
    tenant_id: String,
    /// The language the added roles are named in, a language tag such as `vi`. The console sends
    /// the one it is shown in. Absent, or one the console's language packs do not carry, names them
    /// in English.
    #[serde(default)]
    language: Option<String>,
}

/// What adding the presets did.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(super) struct RolePresetsAdded {
    /// The ids of the roles written by this call.
    created: Vec<String>,
    /// The ids of the presets the tenant already had, left as they are, renamed or changed or not.
    kept: Vec<String>,
    /// The names of the presets not written because a role of the tenant already has that name.
    skipped: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/admin/role-presets",
    extensions(("x-permission" = json!("console.people.manage"))),
    security(("session_cookie" = [])),
    request_body(
        content = AddRolePresetsRequest, description = "`tenant_id`, and optionally `language`, a language tag such as `vi` the \
                       added roles are named in",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = RolePresetsAdded, description = "Each of the six role presets the tenant lacked is now an \
                                      ordinary role, granting what the catalogue's defaults say \
                                      (ADR-0266). `created` lists the ids written, `kept` the ids \
                                      the tenant already had, and `skipped` the names a role of \
                                      the tenant already has. Calling it again writes nothing. \
                                      Audited as `role.seed` when it writes"),
        (status = 400, description = "tenant_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "No such tenant", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry or the people store failed", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "people",
)]
/// HQ adds the role presets its tenant lacks: HQ, Quản lý cửa hàng, Giám sát, Thu ngân, Phục vụ and
/// Bếp, one for each of `pos-core`'s built-in roles ([`crate::starting_roles`]).
///
/// A preset the tenant already has, by its derived id, is kept as it is; one whose name a role of
/// the tenant already has is skipped. What is written is an ordinary role template from then on, which
/// HQ renames, changes or archives in People. Writes are audited as one `role.seed` entry with the
/// ids and counts, never a name.
pub(super) async fn admin_add_role_presets<Rg, A, C>(
    State(state): State<RegistryState<Rg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<AddRolePresetsRequest>,
) -> Response
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManagePeople,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let tenant_id = match parse_ulid_fields([("tenant_id", &request.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    match state.registry.list_tenants().await {
        Ok(tenants) if tenants.iter().any(|row| row.record.tenant_id == tenant_id) => {}
        Ok(_) => return not_found("tenant"),
        Err(error) => return registry_error_response(&error),
    }
    let seeded = match state
        .starting_roles
        .seed(tenant_id, request.language.as_deref())
        .await
    {
        Ok(seeded) => seeded,
        Err(error) => {
            tracing::error!(%error, %tenant_id, "a tenant's role presets could not be written");
            return service_unavailable("people");
        }
    };
    if !seeded.created.is_empty() {
        let after = serde_json::json!({
            "role_template_ids": seeded.created.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "created": seeded.created.len(),
            "kept": seeded.kept.len(),
            "skipped": seeded.skipped.len(),
        });
        audit_action(
            &state.audit,
            &state.clock,
            &context,
            Some(tenant_id),
            "role.seed",
            "tenant",
            &tenant_id.to_string(),
            None,
            Some(after),
        )
        .await;
    }
    (
        StatusCode::OK,
        Json(RolePresetsAdded {
            created: seeded.created.iter().map(ToString::to_string).collect(),
            kept: seeded.kept.iter().map(ToString::to_string).collect(),
            skipped: seeded.skipped,
        }),
    )
        .into_response()
}
