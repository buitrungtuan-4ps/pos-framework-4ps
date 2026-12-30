// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/config/checks`: a check of a chain's pending changes is started and read
//! ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)).
//! The scheduled-publish loop makes it ([`crate::scheduling::Activator`]). Nothing here applies it.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_cloud_api::console::{audit_action, mint_ulid, require_permission};
use pos_cloud_api::response::{
    api_error, api_error_with_details, parse_ulid_fields, service_unavailable,
};
use pos_cloud_config::node_register::is_withdrawn;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use serde::{Deserialize, Serialize};

use super::config_publish::redaction::PRICED_CONFIG_NODES;
use super::store_groups::publishable_membership;
use super::{Json, config_store_error_response, registry_error_response};
use crate::audit::AuditRecorder;
use crate::auth::admin::{AdminRole, AdminStore};
use crate::auth::console_rbac::{ConsolePermission, role_grants};
use crate::change_checks::{
    ChangeCheck, ChangeCheckError, ChangeChecks, CheckCounts, CheckScope, CheckStatus,
    NewChangeCheck,
};
use crate::config_tree::ConfigTreeStore;
use crate::registry::{EntityStatus, RegistryStore};
use crate::store_groups::{StoreGroupId, StoreGroupStore};

/// The nodes the pending bar carries, in the order they are applied (ADR-0262 decision 2): the console's
/// `PENDING_NODES`.
const PENDING_NODES: [&str; 15] = [
    "locale",
    "store_profile",
    "tax",
    "menu",
    "channels",
    "tender",
    "qr",
    "vendors",
    "origins",
    "settings",
    "reason_codes",
    "inventory",
    "floor",
    "permissions",
    "capabilities",
];

/// The stores one page holds when the request names no `page_size`, and the most it may ask for.
const PAGE: usize = 50;
const PAGE_MAX: usize = 200;

/// What the check routes work with.
#[derive(Clone)]
struct ChecksState<K, Rg, Grp, Cfg, A, C> {
    checks: K,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
}

/// A `POST /admin/config/checks` body: the chain, and at most one of the four narrower scopes.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[expect(
    clippy::struct_field_names,
    reason = "each is the name the API gives it everywhere"
)]
struct StartCheckRequest {
    tenant_id: String,
    #[serde(default)]
    brand_id: Option<String>,
    /// An ISO 3166-1 alpha-2 code: the stores whose published `locale` names it.
    #[serde(default)]
    country_code: Option<String>,
    #[serde(default)]
    group_id: Option<String>,
    #[serde(default)]
    store_id: Option<String>,
}

/// A check as the console reads it: small whatever the number of stores, since it is read again while
/// it is on screen.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct ChangeCheckView {
    check_id: String,
    status: CheckStatus,
    /// The brand it was asked for, or `null`.
    #[schema(required = true)]
    brand_id: Option<String>,
    /// The country it was asked for, or `null`.
    #[schema(required = true)]
    country_code: Option<String>,
    /// The store group it was asked for, or `null`.
    #[schema(required = true)]
    group_id: Option<String>,
    /// The one store it was asked for, or `null`. All four `null` is every store.
    #[schema(required = true)]
    store_id: Option<String>,
    /// The admin who started it.
    started_by: String,
    started_at_ms: i64,
    /// When it last changed state: when it was finished, once `ready`.
    updated_at_ms: i64,
    /// The stores it covers.
    stores: u64,
    /// The stores compared so far.
    stores_checked: u64,
    /// The stores where at least one node would change.
    stores_changed: u64,
    /// The stores that could not be compared at all, listed by the stores read without a `node`.
    stores_refused: u64,
    /// The changes found, one for each node at each store.
    changes: u64,
    /// The same for each node that changes or is refused somewhere, in the order they are applied.
    nodes: Vec<NodeCountView>,
}

/// What a check found for one node.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct NodeCountView {
    node: String,
    /// The stores it would change.
    stores_changed: u64,
    /// The stores where its publish would be refused.
    stores_refused: u64,
}

/// What `GET /admin/config/checks` answers.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct NewestCheck {
    /// The chain's newest check, or `null` where none was made.
    #[schema(required = true)]
    check: Option<ChangeCheckView>,
}

/// One page of the stores under a node.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct CheckedStoresPage {
    stores: Vec<CheckedStoreView>,
    /// What the next page is asked with, or `null` on the last.
    #[schema(required = true)]
    next_page_token: Option<String>,
}

/// One store under a node.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct CheckedStoreView {
    store_id: String,
    /// How many fields of the store's document change, or `null` when it is refused.
    #[schema(required = true)]
    fields: Option<u64>,
    /// Why it is refused, or `null`: the publish's own words for a node, `STORE_ARCHIVED` or
    /// `STORE_NOT_READ` for a whole store.
    #[schema(required = true)]
    refusal: Option<String>,
}

/// `GET /admin/config/checks`.
#[derive(Debug, Clone, Deserialize)]
struct CheckQuery {
    tenant_id: String,
}

/// `GET /admin/config/checks/{check_id}/stores`.
#[derive(Debug, Clone, Deserialize)]
struct StoresQuery {
    tenant_id: String,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    page_size: Option<String>,
    #[serde(default)]
    page_token: Option<String>,
}

/// The nodes `role` is not shown: a price is read only with `console.reports.revenue`, and a node a
/// person may not read is in neither the counts nor the differences (ADR-0382 decision 4).
fn withheld_from(role: AdminRole) -> &'static [&'static str] {
    if role_grants(role, ConsolePermission::ReadRevenue) {
        &[]
    } else {
        PRICED_CONFIG_NODES
    }
}

fn checks_unavailable(error: &ChangeCheckError) -> Response {
    tracing::error!(%error, "a change-check operation failed");
    service_unavailable("the check of the pending changes")
}

/// `check` with its counts, as a person holding `role` may read them.
async fn view_of<K: ChangeChecks>(
    checks: &K,
    check: ChangeCheck,
    role: AdminRole,
) -> Result<ChangeCheckView, Response> {
    let CheckCounts {
        stores,
        checked,
        refused,
        changed,
        nodes,
    } = checks
        .counts(check.tenant_id, &check.id, withheld_from(role))
        .await
        .map_err(|error| checks_unavailable(&error))?;
    let (mut brand_id, mut country_code, mut group_id, mut store_id) = (None, None, None, None);
    match check.scope {
        CheckScope::Chain => {}
        CheckScope::Brand(brand) => brand_id = Some(brand),
        CheckScope::Country(country) => country_code = Some(country.as_str().to_owned()),
        CheckScope::Group(group) => group_id = Some(group),
        CheckScope::Store(store) => store_id = Some(store.to_string()),
    }
    let mut nodes: Vec<NodeCountView> = nodes
        .into_iter()
        .map(|counted| NodeCountView {
            node: counted.node,
            stores_changed: counted.changed,
            stores_refused: counted.refused,
        })
        .collect();
    nodes.sort_by_key(|row| PENDING_NODES.iter().position(|node| *node == row.node));
    Ok(ChangeCheckView {
        check_id: check.id,
        status: check.status,
        brand_id,
        country_code,
        group_id,
        store_id,
        started_by: check.created_by,
        started_at_ms: check.created_at_ms,
        updated_at_ms: check.updated_at_ms,
        stores,
        stores_checked: checked,
        stores_changed: changed,
        stores_refused: refused,
        changes: nodes.iter().map(|row| row.stores_changed).sum(),
        nodes,
    })
}

/// The scope a request names, with the active stores it holds now.
async fn scope_of<Rg, Grp, Cfg>(
    (registry, groups, config_trees): (&Rg, &Grp, &Cfg),
    tenant_id: TenantId,
    request: &StartCheckRequest,
) -> Result<(CheckScope, Vec<StoreId>), Response>
where
    Rg: RegistryStore,
    Grp: StoreGroupStore,
    Cfg: ConfigTreeStore,
{
    let active: Vec<_> = registry
        .list_stores(tenant_id)
        .await
        .map_err(|error| registry_error_response(&error))?
        .into_iter()
        .map(|store| store.record)
        .filter(|store| store.status == EntityStatus::Active)
        .collect();
    let all = active.iter();
    let (scope, stores): (_, Vec<StoreId>) = match (
        &request.brand_id,
        &request.country_code,
        &request.group_id,
        &request.store_id,
    ) {
        (None, None, None, None) => (CheckScope::Chain, all.map(|store| store.store_id).collect()),
        (Some(brand), None, None, None) => {
            let [brand] = parse_ulid_fields([("brand_id", brand)])?;
            let of_brand =
                all.filter(|store| store.brand_id.is_some_and(|id| id.as_ulid() == brand));
            (
                CheckScope::Brand(brand.to_string()),
                of_brand.map(|store| store.store_id).collect(),
            )
        }
        (None, Some(code), None, None) => {
            let country = CountryCode::parse(code.trim()).map_err(|_ignored| {
                api_error_with_details(
                    ErrorStatus::InvalidArgument,
                    "country_code is an ISO 3166-1 alpha-2 code, two letters such as VN",
                    &[("country_code", "INVALID_FORMAT")],
                )
            })?;
            let ids: Vec<StoreId> = all.map(|store| store.store_id).collect();
            let published = config_trees
                .published_countries(tenant_id, &ids)
                .await
                .map_err(|error| config_store_error_response(&error))?;
            let in_country = published.into_iter().filter(|(_, code)| *code == country);
            let stores = in_country.map(|(store, _)| store).collect();
            (CheckScope::Country(country), stores)
        }
        (None, None, Some(group), None) => {
            let [group] = parse_ulid_fields([("group_id", group)])?;
            let members =
                publishable_membership(groups, tenant_id, StoreGroupId::new(group)).await?;
            let of_group = all.filter(|store| members.contains(&store.store_id));
            (
                CheckScope::Group(group.to_string()),
                of_group.map(|store| store.store_id).collect(),
            )
        }
        (None, None, None, Some(store)) => {
            let [store] = parse_ulid_fields([("store_id", store)])?;
            let store = StoreId::new(store);
            let one = all.filter(|active| active.store_id == store);
            (
                CheckScope::Store(store),
                one.map(|store| store.store_id).collect(),
            )
        }
        _ => {
            return Err(api_error(
                ErrorStatus::InvalidArgument,
                "name at most one of brand_id, country_code, group_id and store_id",
            ));
        }
    };
    if stores.is_empty() {
        return Err(api_error(
            ErrorStatus::Unprocessable,
            "no active store is in this scope, so there is nothing to check",
        ));
    }
    Ok((scope, stores))
}

#[utoipa::path(
    post,
    path = "/admin/config/checks",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    request_body(
        content = StartCheckRequest, description = "`tenant_id`, and at most one of `brand_id`, `country_code`, \
                       `group_id` and `store_id`; none of them is every store",
        content_type = "application/json",
    ),
    responses(
        (status = 201, body = ChangeCheckView, description = "The check is started: every node the pending bar carries, at every \
                                      active store of the scope as it stands now, is compared with what the store \
                                      runs. It replaces the chain's check that waits at `ready`. A node this role \
                                      may not read is not compared. Nothing is published. Audited as \
                                      `config.check.start`"),
        (status = 400, description = "An id is not a ULID, country_code is not two letters, or more than one scope is named", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store group", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "The chain has a check at work: `details` name it (`check_id`) and who \
                                      started it (`started_by`)", body = crate::openapi_admin::ErrorResponse),
        (status = 422, description = "The scope holds no active store (no store published the country), or the group is archived or empty", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry, the store groups, the stores' configuration or the checks are unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `POST /admin/config/checks` — starts a check of a scope's pending changes.
async fn admin_start_config_check<K, Rg, Grp, Cfg, A, C>(
    State(state): State<ChecksState<K, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<StartCheckRequest>,
) -> Result<Response, Response>
where
    K: ChangeChecks + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await?;
    let [tenant_id] = parse_ulid_fields([("tenant_id", &request.tenant_id)])?;
    let tenant_id = TenantId::new(tenant_id);
    let (scope, stores) = scope_of(
        (&state.registry, &state.groups, &state.config_trees),
        tenant_id,
        &request,
    )
    .await?;
    let role = context.admin.role;
    let now_ms = state.clock.now().as_milliseconds_since_epoch();
    let check = NewChangeCheck {
        id: mint_ulid(now_ms)
            .ok_or_else(|| service_unavailable("the check of the pending changes"))?
            .to_string(),
        tenant_id,
        scope,
        stores,
        nodes: PENDING_NODES
            .into_iter()
            .filter(|node| !withheld_from(role).contains(node) && !is_withdrawn(node))
            .map(str::to_owned)
            .collect(),
        created_by: context.admin.id.clone(),
    };
    let started = state
        .checks
        .start(&check)
        .await
        .map_err(|error| checks_unavailable(&error))?;
    let newest = state
        .checks
        .newest(tenant_id)
        .await
        .map_err(|error| checks_unavailable(&error))?;
    // `None` only if another request replaced it already, which needs it to have finished first.
    let Some(newest) = newest else {
        return Err(service_unavailable("the check of the pending changes"));
    };
    if !started {
        return Err(api_error_with_details(
            ErrorStatus::FailedPrecondition,
            "a check of this chain's pending changes is at work; wait for it to be ready",
            &[
                ("check_id", newest.id.as_str()),
                ("started_by", newest.created_by.as_str()),
            ],
        ));
    }
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "config.check.start",
        "config_check",
        &check.id,
        None,
        Some(serde_json::json!({
            "brand_id": request.brand_id,
            "country_code": request.country_code,
            "group_id": request.group_id,
            "store_id": request.store_id,
            "stores": check.stores.len(),
            "nodes": check.nodes,
        })),
    )
    .await;
    let view = view_of(&state.checks, newest, role).await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

#[utoipa::path(
    get,
    path = "/admin/config/checks",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    params(("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)")),
    responses(
        (status = 200, body = NewestCheck, description = "The chain's newest check, whoever started it: its scope, how many stores it \
                                      has compared, and the changes it found by node. A node this role may not \
                                      read is in none of the counts"),
        (status = 400, description = "tenant_id is not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The checks are unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `GET /admin/config/checks` — the chain's newest check, in counts.
async fn admin_read_config_check<K, Rg, Grp, Cfg, A, C>(
    State(state): State<ChecksState<K, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<CheckQuery>,
) -> Result<Response, Response>
where
    K: ChangeChecks + Clone + Send + Sync + 'static,
    Rg: Clone + Send + Sync + 'static,
    Grp: Clone + Send + Sync + 'static,
    Cfg: Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await?;
    let [tenant_id] = parse_ulid_fields([("tenant_id", &query.tenant_id)])?;
    let newest = state
        .checks
        .newest(TenantId::new(tenant_id))
        .await
        .map_err(|error| checks_unavailable(&error))?;
    let check = match newest {
        Some(check) => Some(view_of(&state.checks, check, context.admin.role).await?),
        None => None,
    };
    Ok(Json(NewestCheck { check }).into_response())
}

#[utoipa::path(
    get,
    path = "/admin/config/checks/{check_id}/stores",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    params(
        ("check_id" = String, Path, description = "The check"),
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
        ("node" = Option<String>, Query, description = "The node whose stores to read. Without it, the stores that could not be compared at all"),
        ("page_size" = Option<u32>, Query, description = "How many stores to return, 1 to 200; 50 when absent"),
        ("page_token" = Option<String>, Query, description = "The `next_page_token` of the page before"),
    ),
    responses(
        (status = 200, body = CheckedStoresPage, description = "One page of the stores the node would change or be refused at, by store id. \
                                      The difference itself is not kept: `POST /admin/config/preview` compiles it \
                                      again for one store. Empty for a node this role may not read, and for a \
                                      check that was replaced"),
        (status = 400, description = "tenant_id is not a ULID, or page_size or page_token is not one this read takes", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The checks are unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `GET /admin/config/checks/{check_id}/stores` — the stores under one node, a page at a time.
async fn admin_list_config_check_stores<K, Rg, Grp, Cfg, A, C>(
    State(state): State<ChecksState<K, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Path(check_id): Path<String>,
    Query(query): Query<StoresQuery>,
) -> Result<Response, Response>
where
    K: ChangeChecks + Clone + Send + Sync + 'static,
    Rg: Clone + Send + Sync + 'static,
    Grp: Clone + Send + Sync + 'static,
    Cfg: Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await?;
    let [tenant_id] = parse_ulid_fields([("tenant_id", &query.tenant_id)])?;
    let size = match query.page_size.as_deref().map(str::parse::<usize>) {
        None => PAGE,
        Some(Ok(size)) if (1..=PAGE_MAX).contains(&size) => size,
        Some(_) => {
            return Err(api_error_with_details(
                ErrorStatus::InvalidArgument,
                format!("page_size is a whole number from 1 to {PAGE_MAX}"),
                &[("page_size", "OUT_OF_RANGE")],
            ));
        }
    };
    let after = match &query.page_token {
        None => None,
        Some(token) => {
            let [store] = parse_ulid_fields([("page_token", token)])?;
            Some(StoreId::new(store))
        }
    };
    if query
        .node
        .as_deref()
        .is_some_and(|node| withheld_from(context.admin.role).contains(&node))
    {
        return Ok(Json(CheckedStoresPage {
            stores: Vec::new(),
            next_page_token: None,
        })
        .into_response());
    }
    // One more than the page, which says whether there is another.
    let mut stores = state
        .checks
        .stores(
            TenantId::new(tenant_id),
            &check_id,
            query.node.as_deref(),
            after,
            size + 1,
        )
        .await
        .map_err(|error| checks_unavailable(&error))?;
    let more = stores.len() > size;
    stores.truncate(size);
    let next_page_token = stores
        .last()
        .filter(|_| more)
        .map(|last| last.store_id.to_string());
    Ok(Json(CheckedStoresPage {
        stores: stores
            .into_iter()
            .map(|store| CheckedStoreView {
                store_id: store.store_id.to_string(),
                fields: store.fields,
                refusal: store.refusal,
            })
            .collect(),
        next_page_token,
    })
    .into_response())
}

/// The three check routes over where checks are kept, and the registry, groups and configuration a
/// scope is read from.
pub fn config_check_router<K, Rg, Grp, Cfg, A, C>(
    checks: K,
    registry: Rg,
    (groups, config_trees): (Grp, Cfg),
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    K: ChangeChecks + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/config/checks",
            post(admin_start_config_check::<K, Rg, Grp, Cfg, A, C>)
                .get(admin_read_config_check::<K, Rg, Grp, Cfg, A, C>),
        )
        .route(
            "/admin/config/checks/{check_id}/stores",
            get(admin_list_config_check_stores::<K, Rg, Grp, Cfg, A, C>),
        )
        .with_state(ChecksState {
            checks,
            registry,
            groups,
            config_trees,
            admin,
            clock,
            audit,
        })
}
