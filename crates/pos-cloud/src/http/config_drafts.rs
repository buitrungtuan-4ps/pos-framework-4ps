// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/config/drafts`: a store's saved, unpublished node bodies, read, discarded and published
//! ([ADR-0331](../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).
//!
//! A draft is saved by its node's own `PUT` with `publish: false` ([`save_node_draft`]). This
//! router lists a store's drafts with whether each is stale, discards one, and publishes one
//! through the node's batch compile, the code the node's `PUT` and the preview share, so a draft
//! cannot be published by looser rules than the button.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{api_error, api_error_with_details, parse_ulid_fields};
use pos_cloud_config::config_drafts::{
    ConfigDraft, ConfigDrafts, base_version, drafts_unavailable, is_draft_node, save_draft,
};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use serde::{Deserialize, Serialize};

use crate::audit::AuditRecorder;
use crate::auth::admin::{AdminContext, AdminStore};
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::{ConfigLevel, ConfigTreeStore};
use crate::http::{Json, PublishedConfig, publish_config_nodes};

mod nodes;

pub use nodes::DraftNodes;

/// The refusal token a stale draft's publish answers with (ADR-0331 decision 5).
pub(in crate::http) const CONFIG_DRAFT_STALE: &str = "CONFIG_DRAFT_STALE";

/// The request body a node's `PUT` saves as its draft when it asked not to publish: the body
/// without the tenant, the store and `publish` itself. `None` when it asked to publish.
pub(in crate::http) fn held_body<T: Serialize>(
    request: &T,
    publish: bool,
) -> Option<serde_json::Value> {
    if publish {
        return None;
    }
    let mut body = serde_json::to_value(request).unwrap_or(serde_json::Value::Null);
    if let Some(fields) = body.as_object_mut() {
        for key in ["tenant_id", "store_id", "publish"] {
            fields.remove(key);
        }
    }
    Some(body)
}

/// A node `PUT` asks not to publish unless it sends `publish: false` (ADR-0331 decision 2).
pub(in crate::http) const fn publish_by_default() -> bool {
    true
}

/// The `audit` `after` of a node publish: the value, naming the version it made (ADR-0331
/// decision 6).
pub(in crate::http) fn with_version(
    mut after: serde_json::Value,
    version: &str,
) -> serde_json::Value {
    if let Some(fields) = after.as_object_mut() {
        fields.insert(
            "config_version_id".to_owned(),
            serde_json::Value::String(version.to_owned()),
        );
    }
    after
}

/// Saves a node's draft for a `PUT` that sent `publish: false`, audits it as
/// `config.<node>.save`, and answers `202` with the draft. `nodes` is what `body` compiles to.
pub(in crate::http) async fn save_node_draft<Cfg, C>(
    (config_trees, clock, drafts, audit): (&Cfg, &C, &dyn ConfigDrafts, &Arc<dyn AuditRecorder>),
    context: &AdminContext,
    (tenant_id, store_id): (TenantId, StoreId),
    node: &str,
    body: serde_json::Value,
    nodes: Vec<(String, serde_json::Value)>,
) -> Response
where
    Cfg: ConfigTreeStore + Sync,
    C: ClockSource,
{
    let saved = save_draft(
        (config_trees, clock, drafts),
        (tenant_id, store_id),
        node,
        body,
        nodes,
        &context.admin.id,
    )
    .await;
    let draft = match saved {
        Ok(draft) => draft,
        Err(refusal) => return refusal,
    };
    let mut after = draft.body.clone();
    if let Some(fields) = after.as_object_mut() {
        fields.insert("published".to_owned(), serde_json::Value::Bool(false));
    }
    audit_action(
        audit,
        clock,
        context,
        Some(tenant_id),
        &format!("config.{node}.save"),
        "store",
        &store_id.to_string(),
        None,
        Some(after),
    )
    .await;
    (StatusCode::ACCEPTED, Json(draft)).into_response()
}

/// The collaborators the draft routes need.
#[derive(Clone)]
struct ConfigDraftsState<Cfg, A, C> {
    config_trees: Cfg,
    drafts: DraftNodes,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
}

/// A store's drafts, each with whether it is stale.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct ConfigDraftsView {
    drafts: Vec<ConfigDraftView>,
}

/// One draft as the console reads it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct ConfigDraftView {
    #[serde(flatten)]
    draft: ConfigDraft,
    /// True when the node has been published since the draft was saved, so the draft was authored
    /// against what the store no longer runs (ADR-0331 decision 5).
    stale: bool,
}

/// `GET /admin/config/drafts`.
#[derive(Debug, Clone, Deserialize)]
struct DraftsQuery {
    tenant_id: String,
    store_id: String,
}

/// `DELETE /admin/config/drafts`.
#[derive(Debug, Clone, Deserialize)]
struct DraftQuery {
    tenant_id: String,
    store_id: String,
    node: String,
}

/// A `POST /admin/config/drafts/publish` body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct PublishDraftRequest {
    tenant_id: String,
    store_id: String,
    /// The node whose draft to publish.
    node: String,
    /// Publish a stale draft anyway, sent only after the person has seen what it changes against
    /// what the store runs now.
    #[serde(default)]
    accept_stale: bool,
}

/// The `(tenant, store)` pair, or the `400` naming the field that is not a ULID.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the 400 the caller returns"
)]
fn parsed_pair(tenant_id: &str, store_id: &str) -> Result<(TenantId, StoreId), Response> {
    let [tenant, store] = parse_ulid_fields([("tenant_id", tenant_id), ("store_id", store_id)])?;
    Ok((TenantId::new(tenant), StoreId::new(store)))
}

/// The `400` for a node no draft is kept for.
fn not_a_draft_node(node: &str) -> Response {
    api_error_with_details(
        ErrorStatus::InvalidArgument,
        format!("{node} is not a node a draft is kept for"),
        &[("node", "INVALID_ENUM_VALUE")],
    )
}

#[utoipa::path(
    get,
    path = "/admin/config/drafts",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The store's tenant (a 26-character ULID)"),
        ("store_id" = String, Query, description = "The store (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = ConfigDraftsView, description = "The store's drafts, in node order: each node's saved body, the \
                                      keys it writes, the version it was saved against, who saved \
                                      it and when, and `stale` when the node was published since \
                                      (ADR-0331)"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The configuration or draft store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `GET /admin/config/drafts` — a store's saved, unpublished node bodies.
async fn admin_list_config_drafts<Cfg, A, C>(
    State(state): State<ConfigDraftsState<Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<DraftsQuery>,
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
    let (tenant_id, store_id) = match parsed_pair(&query.tenant_id, &query.store_id) {
        Ok(pair) => pair,
        Err(refusal) => return refusal,
    };
    let drafts = match state.drafts.store().list(tenant_id, store_id).await {
        Ok(drafts) => drafts,
        Err(error) => return drafts_unavailable(&error),
    };
    let versions = match state.config_trees.node_versions(tenant_id, store_id).await {
        Ok(versions) => versions,
        Err(error) => return pos_cloud_config::route::config_store_error_response(&error),
    };
    let drafts = drafts
        .into_iter()
        .map(|draft| ConfigDraftView {
            stale: pos_cloud_config::config_drafts::newest_version_of(
                versions.as_ref(),
                &draft.node_keys,
            ) != draft.base_version_id,
            draft,
        })
        .collect();
    (StatusCode::OK, Json(ConfigDraftsView { drafts })).into_response()
}

#[utoipa::path(
    delete,
    path = "/admin/config/drafts",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The store's tenant (a 26-character ULID)"),
        ("store_id" = String, Query, description = "The store (a 26-character ULID)"),
        ("node" = String, Query, description = "The node whose draft to discard"),
    ),
    responses(
        (status = 204, description = "Discarded, audited as `config.<node>.discard`; nothing is published"),
        (status = 400, description = "tenant_id or store_id is not a ULID, or node is not one a draft is kept for", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The store has no draft of that node", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The draft store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `DELETE /admin/config/drafts` — discards one node's draft at a store.
async fn admin_discard_config_draft<Cfg, A, C>(
    State(state): State<ConfigDraftsState<Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<DraftQuery>,
) -> Response
where
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, store_id) = match parsed_pair(&query.tenant_id, &query.store_id) {
        Ok(pair) => pair,
        Err(refusal) => return refusal,
    };
    if !is_draft_node(&query.node) {
        return not_a_draft_node(&query.node);
    }
    match state
        .drafts
        .store()
        .delete(tenant_id, store_id, &query.node)
        .await
    {
        Ok(true) => {}
        Ok(false) => return no_draft(&query.node),
        Err(error) => return drafts_unavailable(&error),
    }
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        &format!("config.{}.discard", query.node),
        "store",
        &store_id.to_string(),
        None,
        None,
    )
    .await;
    StatusCode::NO_CONTENT.into_response()
}

/// The `404` for a store with no draft of `node`.
fn no_draft(node: &str) -> Response {
    api_error(
        ErrorStatus::NotFound,
        format!("the store has no draft of {node}"),
    )
}

#[utoipa::path(
    post,
    path = "/admin/config/drafts/publish",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    request_body(
        content = PublishDraftRequest, description = "`tenant_id`, `store_id`, `node`, and optionally `accept_stale`",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = PublishedConfig, description = "The draft, compiled and checked by the node's own publish, is \
                                      the store's new version, and the draft is deleted. Audited as \
                                      the node's publish, naming the version and who saved the draft \
                                      when"),
        (status = 400, description = "tenant_id or store_id is not a ULID, node is not one a draft is kept for, the body \
                                      no longer compiles, or a value needs a recorded confirmation first", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The store has no draft of that node", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "CONFIG_DRAFT_STALE: the node was published since the draft was saved, and \
                                      accept_stale was not sent", body = crate::openapi_admin::ErrorResponse),
        (status = 412, description = "Every attempt to write the store's configuration lost a race: try again", body = crate::openapi_admin::ErrorResponse),
        (status = 422, description = "The store's configuration would not validate with the node", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The configuration or draft store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `POST /admin/config/drafts/publish` — publishes one node's draft at a store.
async fn admin_publish_config_draft<Cfg, A, C>(
    State(state): State<ConfigDraftsState<Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<PublishDraftRequest>,
) -> Response
where
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (tenant_id, store_id) = match parsed_pair(&request.tenant_id, &request.store_id) {
        Ok(pair) => pair,
        Err(refusal) => return refusal,
    };
    let Some(compiler) = state.drafts.compile_of(&request.node) else {
        return not_a_draft_node(&request.node);
    };
    let draft = match state.drafts.store().list(tenant_id, store_id).await {
        Ok(drafts) => drafts.into_iter().find(|draft| draft.node == request.node),
        Err(error) => return drafts_unavailable(&error),
    };
    let Some(draft) = draft else {
        return no_draft(&request.node);
    };
    if !request.accept_stale
        && let Err(refusal) =
            still_current(&state.config_trees, (tenant_id, store_id), &draft).await
    {
        return refusal;
    }
    let nodes = match compiler.compile(tenant_id, store_id, &draft.body).await {
        Ok(nodes) => nodes,
        Err(refusal) => return refusal,
    };
    let after = serde_json::Value::Object(nodes.iter().cloned().collect());
    let id = match publish_config_nodes(
        &state.config_trees,
        &state.clock,
        tenant_id,
        store_id,
        ConfigLevel::Store,
        nodes,
    )
    .await
    {
        Ok(id) => id,
        Err(refusal) => return refusal,
    };
    // A draft left behind by a failure here equals what the store now runs: not pending.
    if let Err(error) = state
        .drafts
        .store()
        .delete(tenant_id, store_id, &draft.node)
        .await
    {
        tracing::warn!(%error, "a published draft could not be deleted");
    }
    let after = published_after(after, &id.to_string(), &draft);
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        compiler.audit_action(),
        "store",
        &store_id.to_string(),
        None,
        Some(after),
    )
    .await;
    (
        StatusCode::OK,
        Json(PublishedConfig {
            config_version_id: id.to_string(),
        }),
    )
        .into_response()
}

/// `Ok` while no version has written the draft's keys since it was saved; else the `409`
/// `CONFIG_DRAFT_STALE` (ADR-0331 decision 5).
async fn still_current<Cfg: ConfigTreeStore + Sync>(
    config_trees: &Cfg,
    (tenant_id, store_id): (TenantId, StoreId),
    draft: &ConfigDraft,
) -> Result<(), Response> {
    let now = base_version(config_trees, tenant_id, store_id, &draft.node_keys).await?;
    if now == draft.base_version_id {
        return Ok(());
    }
    Err(api_error_with_details(
        ErrorStatus::FailedPrecondition,
        format!(
            "{} was published since this draft was saved: review it against what the store runs \
             now",
            draft.node
        ),
        &[("node", CONFIG_DRAFT_STALE)],
    ))
}

/// A draft publish's audit `after`: what was published, the version it made, and who saved the
/// draft when (ADR-0331 decision 6).
fn published_after(
    published: serde_json::Value,
    version: &str,
    draft: &ConfigDraft,
) -> serde_json::Value {
    let mut after = with_version(published, version);
    if let Some(fields) = after.as_object_mut() {
        fields.insert(
            "saved_by".to_owned(),
            serde_json::Value::String(draft.saved_by.clone()),
        );
        fields.insert(
            "save_time".to_owned(),
            serde_json::to_value(draft.save_time).unwrap_or(serde_json::Value::Null),
        );
    }
    after
}

/// The draft routes (ADR-0331 decision 3), behind [`ConsolePermission::PublishConfig`].
pub fn config_drafts_router<Cfg, A, C>(
    config_trees: Cfg,
    drafts: DraftNodes,
    admin: A,
    clock: C,
    audit: Arc<dyn AuditRecorder>,
) -> Router
where
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/config/drafts",
            get(admin_list_config_drafts::<Cfg, A, C>)
                .delete(admin_discard_config_draft::<Cfg, A, C>),
        )
        .route(
            "/admin/config/drafts/publish",
            post(admin_publish_config_draft::<Cfg, A, C>),
        )
        .with_state(ConfigDraftsState {
            config_trees,
            drafts,
            admin,
            clock,
            audit,
        })
}
