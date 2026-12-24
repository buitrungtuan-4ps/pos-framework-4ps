// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/grants`: list, grant and revoke an employee's role at a scope
//! ([ADR-0296](../../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)).

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, mint_ulid, require_permission};
use pos_cloud_api::refusal::{accepted_tokens, enum_refusal, not_found};
use pos_cloud_api::response::{StoresPublished, api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::wire_enum::{Open, WireEnum as _};
use serde::Deserialize;

use super::PeopleState;
use super::checks::refuse_unassignable;
use super::publish::{PermissionsPublishResult, store_country};
use super::requests::{people_entropy_unavailable, people_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::grants::{Grant, GrantId, GrantScopeKind, NewGrant, ScopeRefusal, StoreGrantScope};
use crate::people::{
    AssignmentScope, AssignmentStore, AssignmentStoreError, EmployeeId, EmployeeStore,
    RoleTemplateId, RoleTemplateStore,
};
use crate::registry::RegistryStore;

/// `GET /admin/grants`: the tenant, and optionally one employee.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct GrantListQuery {
    /// The tenant whose grants to list (a 26-character ULID).
    tenant_id: String,
    /// Only this employee's grants.
    #[serde(default)]
    employee_id: Option<String>,
}

/// `DELETE /admin/grants/{grant_id}`: the owning tenant.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct GrantTenantQuery {
    /// The tenant that owns the grant (a 26-character ULID).
    tenant_id: String,
}

/// `POST /admin/grants`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CreateGrantRequest {
    /// The tenant (a ULID).
    tenant_id: String,
    /// The employee who will hold the role (a ULID).
    employee_id: String,
    /// The role (a ULID).
    role_template_id: String,
    /// Where it applies.
    scope_kind: Open<GrantScopeKind>,
    /// The ISO 3166-1 alpha-2 code for `GRANT_SCOPE_COUNTRY`, the store group's or store's ULID,
    /// absent for `GRANT_SCOPE_TENANT`.
    #[serde(default)]
    scope_id: Option<String>,
}

/// What a grant's create answers: its id, and how publishing to each store it reached went.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(super) struct GrantCreated {
    /// The new grant's id, a ULID.
    grant_id: String,
    /// One result per store the grant reached.
    stores: Vec<PermissionsPublishResult>,
}

#[utoipa::path(
    get,
    path = "/admin/grants",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.read"))),
    params(GrantListQuery),
    responses(
        (status = 200, body = [Grant], description = "The tenant's active grants, oldest first: \
                                      ids and scopes, never a name"),
        (status = 400, description = "tenant_id or employee_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// Lists the tenant's active grants, or one employee's (ADR-0296). Assignments are listed by
/// `GET /admin/assignments` as before; both count at a store.
pub(super) async fn admin_list_grants<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<GrantListQuery>,
) -> Response
where
    P: AssignmentStore + Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    Cfg: Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ReadPeople,
    )
    .await
    {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let employee_id = match query.employee_id.as_deref() {
        None => None,
        Some(id) => match parse_ulid_fields([("employee_id", id)]) {
            Ok([id]) => Some(EmployeeId::new(id)),
            Err(refusal) => return refusal,
        },
    };
    match state.people.list_grants(tenant_id, employee_id).await {
        Ok(grants) => (StatusCode::OK, Json(grants)).into_response(),
        Err(error) => people_error_response(&error),
    }
}

#[utoipa::path(
    post,
    path = "/admin/grants",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.manage"))),
    request_body(content = CreateGrantRequest, content_type = "application/json"),
    responses(
        (status = 201, body = GrantCreated, description = "Granted, and published at once to every \
                                      open store the scope reaches (a country's: those whose \
                                      published locale names it), each with its `outcome`"),
        (status = 400, description = "An id is not a ULID; scope_kind is absent or not one of \
                                      `GRANT_SCOPE_TENANT`, `_COUNTRY`, `_STORE_GROUP`, `_STORE`; or \
                                      scope_id is missing, stray or malformed for it", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no such employee, role, store or store group; \
                                      the error names employee_id, role_template_id, store_id or \
                                      store_group_id for the scope_id", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 409, description = "The employee, role, store or store group is archived, or the \
                                      employee already holds that role there. Nothing is written", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store, the registry, the store groups, the \
                                      configuration or the entropy source is unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// Grants an employee a role at a scope (ADR-0296). Every id is checked before anything is
/// written, as an assignment's are. Audited `grant.create` with ids only (ADR-0070), and published
/// at once to every open store the grant reaches.
pub(super) async fn admin_create_grant<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<CreateGrantRequest>,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    R: RegistryStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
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
    let (tenant_id, employee_id, role_template_id, scope) = match requested_grant(&request) {
        Ok(fields) => fields,
        Err(refusal) => return refusal,
    };
    let checked = refuse_unassignable(
        &state,
        tenant_id,
        employee_id,
        checked_scope(scope),
        role_template_id,
    )
    .await;
    if let Err(refusal) = checked {
        return refusal;
    }
    let reached = match grant_reach(&state, tenant_id, scope).await {
        Ok(stores) => stores,
        Err(refusal) => return refusal,
    };
    let Some(grant_id) =
        mint_ulid(state.clock.now().as_milliseconds_since_epoch()).map(GrantId::new)
    else {
        return people_entropy_unavailable();
    };
    let grant = NewGrant {
        grant_id,
        tenant_id,
        employee_id,
        role_template_id,
        scope,
        created_by: context.admin.id.clone(),
    };
    match state.people.grant(&grant).await {
        Ok(()) => {
            let id = grant_id.to_string();
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "grant.create",
                "grant",
                &id,
                None,
                Some(grant_audit(&grant.listed())),
            )
            .await;
            let stores = state
                .publisher()
                .publish_all(&context, tenant_id, &reached, ("grant_id", &id))
                .await;
            let created = GrantCreated {
                grant_id: id,
                stores,
            };
            (StatusCode::CREATED, Json(created)).into_response()
        }
        Err(AssignmentStoreError::AlreadyAssigned(_)) => api_error_with_details(
            ErrorStatus::AlreadyExists,
            "the employee already holds that role there: revoke that grant instead",
            &[("scope_id", "ALREADY_EXISTS")],
        ),
        Err(error) => people_error_response(&error),
    }
}

#[utoipa::path(
    delete,
    path = "/admin/grants/{grant_id}",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.manage"))),
    params(
        ("grant_id" = String, Path, description = "The grant's 26-character ULID"),
        GrantTenantQuery,
    ),
    responses(
        (status = 200, body = StoresPublished<PermissionsPublishResult>, description = "Revoked, \
                                      and every open store the grant reached is published at once"),
        (status = 400, description = "tenant_id or grant_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no active grant with that id", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store, the registry, the store groups or the \
                                      configuration is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// Revokes a grant: the row stays, stamped with who revoked it and when, and every store it reached
/// is published at once. Audited `grant.revoke` with ids only.
pub(super) async fn admin_revoke_grant<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Path(grant_id): Path<String>,
    Query(query): Query<GrantTenantQuery>,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    R: RegistryStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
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
    let (tenant_id, grant_id) =
        match parse_ulid_fields([("tenant_id", &query.tenant_id), ("grant_id", &grant_id)]) {
            Ok([tenant, grant]) => (TenantId::new(tenant), GrantId::new(grant)),
            Err(refusal) => return refusal,
        };
    let grant = match state.people.get_grant(tenant_id, grant_id).await {
        Ok(Some(grant)) => grant,
        Ok(None) => return not_found("grant"),
        Err(error) => return people_error_response(&error),
    };
    let reached = match grant.scope() {
        Some(scope) => match grant_reach(&state, tenant_id, scope).await {
            Ok(stores) => stores,
            Err(refusal) => return refusal,
        },
        None => BTreeSet::new(),
    };
    match state
        .people
        .revoke_grant(tenant_id, grant_id, &context.admin.id)
        .await
    {
        Ok(true) => {
            let id = grant_id.to_string();
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "grant.revoke",
                "grant",
                &id,
                Some(grant_audit(&grant)),
                None,
            )
            .await;
            state
                .publisher()
                .publish_each(&context, tenant_id, &reached, ("grant_id", &id))
                .await
        }
        Ok(false) => not_found("grant"),
        Err(error) => people_error_response(&error),
    }
}

/// The ids and the scope a create names, or the `400` for the first that is wrong.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the 400 the route returns"
)]
fn requested_grant(
    request: &CreateGrantRequest,
) -> Result<(TenantId, EmployeeId, RoleTemplateId, StoreGrantScope), Response> {
    let [tenant, employee, role] = parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("employee_id", &request.employee_id),
        ("role_template_id", &request.role_template_id),
    ])?;
    let scope = StoreGrantScope::parse(request.scope_kind.known(), request.scope_id.as_deref())
        .map_err(|refusal| match refusal {
            ScopeRefusal::Kind => {
                enum_refusal("scope_kind", accepted_tokens::<GrantScopeKind>().skip(1))
            }
            ScopeRefusal::Id => api_error_with_details(
                ErrorStatus::InvalidArgument,
                "scope_id is missing, stray or malformed for the scope_kind sent",
                &[("scope_id", "INVALID")],
            ),
        })?;
    Ok((
        TenantId::new(tenant),
        EmployeeId::new(employee),
        RoleTemplateId::new(role),
        scope,
    ))
}

/// The scope whose ids [`refuse_unassignable`] checks: a country names no store or group, so only
/// the person and the role are checked, as for every store of the tenant.
const fn checked_scope(scope: StoreGrantScope) -> AssignmentScope {
    match scope {
        StoreGrantScope::Store(store) => AssignmentScope::Store(store),
        StoreGrantScope::StoreGroup(group) => AssignmentScope::StoreGroup(group),
        StoreGrantScope::Tenant | StoreGrantScope::Country(_) => AssignmentScope::Tenant,
    }
}

/// The stores a grant reaches now: as an assignment at the same scope does, and for a country the
/// open stores whose published locale names it.
pub(super) async fn grant_reach<P, R, Cfg, A, C>(
    state: &PeopleState<P, R, Cfg, A, C>,
    tenant_id: TenantId,
    scope: StoreGrantScope,
) -> Result<BTreeSet<StoreId>, Response>
where
    R: RegistryStore,
    Cfg: ConfigTreeStore,
{
    let stores = state
        .stores_reached(tenant_id, [checked_scope(scope)])
        .await?;
    let StoreGrantScope::Country(code) = scope else {
        return Ok(stores);
    };
    let mut in_country = BTreeSet::new();
    for store_id in stores {
        if store_country(&state.config_trees, tenant_id, store_id).await? == Some(code) {
            in_country.insert(store_id);
        }
    }
    Ok(in_country)
}

/// The trail's record of a grant: ids and the scope, never a name (ADR-0070).
fn grant_audit(grant: &Grant) -> serde_json::Value {
    serde_json::json!({
        "id": grant.grant_id.to_string(),
        "employee_id": grant.employee_id.to_string(),
        "role_template_id": grant.role_template_id.to_string(),
        "scope_kind": grant.scope_kind.known().as_wire(),
        "scope_id": grant.scope_id,
    })
}
