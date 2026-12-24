// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/people/grant-resolution`: how the tenant's grants combine at a store, the preview of who
//! would lose what under the other rule, and the audited switch
//! ([ADR-0296](../../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)
//! decisions 1 and 4).

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::refusal::{accepted_tokens, enum_refusal};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::people::{PublishedPermissions, PublishedStaffMember};
use pos_proto::wire_enum::{Open, WireEnum as _};
use serde::{Deserialize, Serialize};

use super::PeopleState;
use super::publish::{PermissionsPublishResult, held_roles, store_locale};
use super::requests::people_error_response;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::grants::GrantResolution;
use crate::people::{
    AssignmentScope, AssignmentStore, Employee, EmployeeStore, RoleTemplate, RoleTemplateStore,
};
use crate::people_compiler::{StoreFacts, compile_roster};
use crate::registry::RegistryStore;

/// The most loss rows a preview lists; past it `truncated` is set and the counts still cover all.
const MAX_LOSS_ROWS: usize = 5_000;

/// `GET /admin/people/grant-resolution` and its preview: the tenant, and the rule to preview.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct GrantResolutionQuery {
    /// The tenant (a 26-character ULID).
    tenant_id: String,
    /// The rule to preview, `GRANT_RESOLUTION_UNION` or `GRANT_RESOLUTION_MOST_SPECIFIC`; the
    /// other one than the tenant's when absent.
    #[serde(default)]
    #[param(value_type = Option<String>)]
    grant_resolution: Option<Open<GrantResolution>>,
}

/// What the tenant runs.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(super) struct GrantResolutionView {
    /// How the tenant's grants combine at a store now.
    grant_resolution: Open<GrantResolution>,
}

/// One person at one store who would hold less under the previewed rule. Ids and the staff code,
/// never a name (ADR-0070).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
pub(super) struct GrantResolutionLoss {
    /// The store.
    store_id: String,
    /// The person.
    employee_id: String,
    /// Their staff code.
    employee_code: String,
    /// Permissions they hold directly now and would not.
    permissions_lost: Vec<String>,
    /// Permissions they hold with approval now and would not hold at all.
    permissions_with_approval_lost: Vec<String>,
    /// Their discount ceiling now, when it would fall.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    discount_ceiling_minor_before: Option<i64>,
    /// What it would fall to; absent means no ceiling, every discount needing a manager.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    discount_ceiling_minor_after: Option<i64>,
}

/// The readiness preview: everyone who would lose something, and the digest a switch names.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(super) struct GrantResolutionPreview {
    /// What the tenant runs now.
    grant_resolution: Open<GrantResolution>,
    /// The rule previewed.
    target: Open<GrantResolution>,
    /// Each person and store that would lose something, by store then staff code.
    losses: Vec<GrantResolutionLoss>,
    /// How many people would lose something somewhere.
    people_affected: usize,
    /// How many open stores would publish a narrower roster.
    stores_affected: usize,
    /// Whether `losses` stopped at its limit.
    truncated: bool,
    /// What `PUT /admin/people/grant-resolution` must name: it changes whenever the losses do.
    preview_digest: String,
}

/// `PUT /admin/people/grant-resolution`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct SetGrantResolutionRequest {
    /// The tenant (a ULID).
    tenant_id: String,
    /// The rule to switch to.
    grant_resolution: Open<GrantResolution>,
    /// The `preview_digest` of the preview of that rule, read just before.
    preview_digest: String,
}

/// What a switch answers: the rule now, and how publishing each open store went.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(super) struct GrantResolutionSet {
    /// How the tenant's grants combine now.
    grant_resolution: Open<GrantResolution>,
    /// One result per open store, each republished under the new rule.
    stores: Vec<PermissionsPublishResult>,
}

#[utoipa::path(
    get,
    path = "/admin/people/grant-resolution",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.read"))),
    params(GrantResolutionQuery),
    responses(
        (status = 200, body = GrantResolutionView, description = "The tenant's rule: \
                                      `GRANT_RESOLUTION_UNION` until it switches"),
        (status = 400, description = "tenant_id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// Reads how the tenant's grants combine at a store (ADR-0296 decision 1).
pub(super) async fn admin_get_grant_resolution<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<GrantResolutionQuery>,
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
    match state.people.grant_resolution(tenant_id).await {
        Ok(resolution) => (
            StatusCode::OK,
            Json(GrantResolutionView {
                grant_resolution: Open::from_known(resolution),
            }),
        )
            .into_response(),
        Err(error) => people_error_response(&error),
    }
}

#[utoipa::path(
    get,
    path = "/admin/people/grant-resolution/preview",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.read"))),
    params(GrantResolutionQuery),
    responses(
        (status = 200, body = GrantResolutionPreview, description = "Everyone who would lose a \
                                      permission, a permission with approval or ceiling, at which \
                                      open store, under the previewed rule; writes nothing"),
        (status = 400, description = "tenant_id is not a ULID, or grant_resolution is not a rule", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store, the registry, the store groups or the \
                                      configuration is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// The readiness preview HQ reads before switching (ADR-0296 decision 4): every open store's roster
/// compiled under both rules, and each person who would hold less under the previewed one.
pub(super) async fn admin_preview_grant_resolution<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<GrantResolutionQuery>,
) -> Response
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore + Clone + Send + Sync + 'static,
    R: RegistryStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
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
    let target = match query.grant_resolution.map(|open| open.known()) {
        Some(GrantResolution::Unspecified) => return resolution_refusal(),
        known => known,
    };
    match preview(&state, tenant_id, target).await {
        Ok(preview) => (StatusCode::OK, Json(preview)).into_response(),
        Err(refusal) => refusal,
    }
}

#[utoipa::path(
    put,
    path = "/admin/people/grant-resolution",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.people.manage"))),
    request_body(content = SetGrantResolutionRequest, content_type = "application/json"),
    responses(
        (status = 200, body = GrantResolutionSet, description = "Switched, audited \
                                      `people.grant_resolution.set`, and every open store \
                                      republished under the new rule; a switch to the rule the \
                                      tenant runs writes and publishes nothing"),
        (status = 400, description = "tenant_id is not a ULID, or grant_resolution is not a rule", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.people.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 409, description = "PREVIEW_STALE: preview_digest is not the preview of this \
                                      rule as the tenant's people stand now. Read the preview again", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The people store, the registry, the store groups or the \
                                      configuration is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "people",
)]
/// Switches how the tenant's grants combine (ADR-0296 decision 4): an explicit act that names the
/// preview it was decided on, so nobody switches on a stale list.
pub(super) async fn admin_set_grant_resolution<P, R, Cfg, A, C>(
    State(state): State<PeopleState<P, R, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<SetGrantResolutionRequest>,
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
    let tenant_id = match parse_ulid_fields([("tenant_id", &request.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let target = request.grant_resolution.known();
    if target == GrantResolution::Unspecified {
        return resolution_refusal();
    }
    let preview = match preview(&state, tenant_id, Some(target)).await {
        Ok(preview) => preview,
        Err(refusal) => return refusal,
    };
    if preview.preview_digest != request.preview_digest {
        return api_error_with_details(
            ErrorStatus::AlreadyExists,
            "the preview has changed since it was read: read it again before switching",
            &[("preview_digest", "PREVIEW_STALE")],
        );
    }
    let current = preview.grant_resolution.known();
    if current == target {
        let unchanged = GrantResolutionSet {
            grant_resolution: Open::from_known(current),
            stores: Vec::new(),
        };
        return (StatusCode::OK, Json(unchanged)).into_response();
    }
    if let Err(error) = state
        .people
        .set_grant_resolution(tenant_id, target, &context.admin.id)
        .await
    {
        return people_error_response(&error);
    }
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "people.grant_resolution.set",
        "tenant",
        &tenant_id.to_string(),
        Some(serde_json::json!({ "grant_resolution": current.as_wire() })),
        Some(serde_json::json!({
            "grant_resolution": target.as_wire(),
            "people_affected": preview.people_affected,
            "stores_affected": preview.stores_affected,
        })),
    )
    .await;
    let stores = match state
        .stores_reached(tenant_id, [AssignmentScope::Tenant])
        .await
    {
        Ok(stores) => stores,
        Err(refusal) => return refusal,
    };
    let results = state
        .publisher()
        .publish_all(
            &context,
            tenant_id,
            &stores,
            ("grant_resolution", target.as_wire()),
        )
        .await;
    let set = GrantResolutionSet {
        grant_resolution: Open::from_known(target),
        stores: results,
    };
    (StatusCode::OK, Json(set)).into_response()
}

fn resolution_refusal() -> Response {
    enum_refusal(
        "grant_resolution",
        accepted_tokens::<GrantResolution>().skip(1),
    )
}

/// Every open store's roster under the tenant's rule and under `target` (the other rule when
/// `None`), and who would hold less.
async fn preview<P, R, Cfg, A, C>(
    state: &PeopleState<P, R, Cfg, A, C>,
    tenant_id: TenantId,
    target: Option<GrantResolution>,
) -> Result<GrantResolutionPreview, Response>
where
    P: EmployeeStore + RoleTemplateStore + AssignmentStore,
    R: RegistryStore,
    Cfg: ConfigTreeStore,
{
    let people = &state.people;
    let current = crate::grants::GrantStore::grant_resolution(people, tenant_id)
        .await
        .map_err(|error| people_error_response(&error))?;
    let target = target.unwrap_or(match current {
        GrantResolution::MostSpecific => GrantResolution::Union,
        GrantResolution::Union | GrantResolution::Unspecified => GrantResolution::MostSpecific,
    });
    let employees: Vec<Employee> = EmployeeStore::list(people, tenant_id)
        .await
        .map_err(|error| people_error_response(&error))?
        .into_iter()
        .map(|employee| employee.record)
        .collect();
    let roles: Vec<RoleTemplate> = RoleTemplateStore::list(people, tenant_id)
        .await
        .map_err(|error| people_error_response(&error))?
        .into_iter()
        .map(|role| role.record)
        .collect();
    let stores = state
        .stores_reached(tenant_id, [AssignmentScope::Tenant])
        .await?;
    let mut losses = Vec::new();
    let mut people_affected = BTreeSet::new();
    let mut stores_affected = 0;
    for store_id in stores {
        let locale = store_locale(&state.config_trees, tenant_id, store_id).await?;
        let country = locale.country;
        let assignments = AssignmentStore::list_for_store(people, tenant_id, store_id)
            .await
            .map_err(|error| people_error_response(&error))?;
        let grants =
            crate::grants::GrantStore::list_grants_for_store(people, tenant_id, store_id, country)
                .await
                .map_err(|error| people_error_response(&error))?;
        let held = held_roles(&assignments, &grants);
        let store = StoreFacts {
            tenant_id,
            store_id,
            country,
            currency: locale.currency,
        };
        let compile = |resolution| {
            compile_roster(
                store,
                resolution,
                &employees,
                &roles,
                &held,
                &BTreeMap::new(),
            )
        };
        let lost = roster_losses(&compile(current), &compile(target));
        if !lost.is_empty() {
            stores_affected += 1;
        }
        for loss in lost {
            people_affected.insert(loss.employee_id.clone());
            losses.push(loss);
        }
    }
    let mut hasher = DefaultHasher::new();
    (current.as_wire(), target.as_wire(), &losses).hash(&mut hasher);
    let truncated = losses.len() > MAX_LOSS_ROWS;
    losses.truncate(MAX_LOSS_ROWS);
    Ok(GrantResolutionPreview {
        grant_resolution: Open::from_known(current),
        target: Open::from_known(target),
        losses,
        people_affected: people_affected.len(),
        stores_affected,
        truncated,
        // A staleness token, not a security control: the switch is gated by its permission. The
        // hasher is stable within a release; across one, a mismatch only asks for a new preview.
        preview_digest: format!("{:016x}", hasher.finish()),
    })
}

/// Who holds less in `after` than in `before`, at one store.
fn roster_losses(
    before: &PublishedPermissions,
    after: &PublishedPermissions,
) -> Vec<GrantResolutionLoss> {
    let after_by_id: BTreeMap<_, &PublishedStaffMember> = after
        .staff
        .iter()
        .map(|member| (member.id.clone(), member))
        .collect();
    let store_id = before.store_id.clone().unwrap_or_default();
    before
        .staff
        .iter()
        .filter_map(|member| {
            let now = after_by_id.get(&member.id).copied();
            let direct: BTreeSet<&String> = now
                .map(|m| m.permissions.iter().collect())
                .unwrap_or_default();
            let approval: BTreeSet<&String> = now
                .map(|m| m.permissions_with_approval.iter().collect())
                .unwrap_or_default();
            let permissions_lost: Vec<String> = member
                .permissions
                .iter()
                .filter(|p| !direct.contains(p))
                .cloned()
                .collect();
            let permissions_with_approval_lost: Vec<String> = member
                .permissions_with_approval
                .iter()
                .filter(|p| !direct.contains(p) && !approval.contains(p))
                .cloned()
                .collect();
            let ceiling_after = now.and_then(|m| m.discount_ceiling_minor);
            let ceiling_falls = ceiling_after < member.discount_ceiling_minor;
            if permissions_lost.is_empty()
                && permissions_with_approval_lost.is_empty()
                && !ceiling_falls
            {
                return None;
            }
            Some(GrantResolutionLoss {
                store_id: store_id.clone(),
                employee_id: member.id.clone().unwrap_or_default(),
                employee_code: member.code.clone(),
                permissions_lost,
                permissions_with_approval_lost,
                discount_ceiling_minor_before: member
                    .discount_ceiling_minor
                    .filter(|_| ceiling_falls),
                discount_ceiling_minor_after: ceiling_after.filter(|_| ceiling_falls),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pos_proto::people::{PublishedPermissions, PublishedStaffMember};

    use super::roster_losses;

    fn member(
        permissions: &[&str],
        approval: &[&str],
        ceiling: Option<i64>,
    ) -> PublishedStaffMember {
        PublishedStaffMember {
            id: Some("01J0000000000000000000000E".to_owned()),
            code: "S01".to_owned(),
            name: "Staff".to_owned(),
            permissions: permissions.iter().map(|p| (*p).to_owned()).collect(),
            permissions_with_approval: approval.iter().map(|p| (*p).to_owned()).collect(),
            discount_ceiling_minor: ceiling,
            pin_phc: None,
            role_ids: Vec::new(),
        }
    }

    fn roster(member: PublishedStaffMember) -> PublishedPermissions {
        PublishedPermissions {
            store_id: Some("01J0000000000000000000000S".to_owned()),
            enforced: false,
            staff: vec![member],
        }
    }

    #[test]
    fn a_direct_permission_that_becomes_approval_is_lost_directly_only() {
        let before = roster(member(&["a", "b"], &["c"], Some(100)));
        let after = roster(member(&["a"], &["b"], Some(0)));
        let losses = roster_losses(&before, &after);
        assert_eq!(losses.len(), 1);
        assert_eq!(losses[0].permissions_lost, vec!["b".to_owned()]);
        assert_eq!(
            losses[0].permissions_with_approval_lost,
            vec!["c".to_owned()]
        );
        assert_eq!(losses[0].discount_ceiling_minor_before, Some(100));
        assert_eq!(losses[0].discount_ceiling_minor_after, Some(0));
    }

    #[test]
    fn holding_as_much_or_more_is_no_loss() {
        let before = roster(member(&["a"], &["c"], Some(0)));
        let after = roster(member(&["a", "c"], &[], Some(10)));
        assert!(roster_losses(&before, &after).is_empty());
    }
}
