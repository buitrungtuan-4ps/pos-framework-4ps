// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What publishing a node would change, and `/admin/config/preview` (roadmap-v3 F11).

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use serde::{Deserialize, Serialize};

use super::load_tree_for_write;
use super::redaction::config_redacted_for;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::merge::{diff, merge_layers};
use crate::config_tree::validate::ConfigValidator;
use crate::config_tree::{CapabilityValidator, ConfigLevel, ConfigTreeState, ConfigTreeStore};
use crate::http::config_drafts::DraftNodes;
use crate::http::settings::SettingsCompile;
use crate::http::store_groups::{BatchNode, unknown_batch_node};
use crate::http::{Json, unprocessable_violations};
use pos_cloud_config::config_drafts::{drafts_unavailable, is_draft_node};

/// What publishing a candidate node *would* change, computed without minting a version or saving:
/// the RFC 7386 merge patch from the store's current effective document to the candidate, so the
/// console can show a real before/after before anyone commits ([ADR-0077](../../../docs/adr/0077-campaigns-and-scheduling.md)).
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(in crate::http) struct ConfigPreview {
    /// The version the diff is computed against — the store's current version — or `null` when the
    /// store has no published configuration yet (the candidate is then entirely new).
    #[schema(required = true)]
    pub(in crate::http) from_version_id: Option<String>,
    /// The RFC 7386 merge patch a publish would apply to the effective document. An empty object
    /// means the candidate composes to exactly today's effective document.
    pub(in crate::http) diff: serde_json::Value,
    /// True when `diff` is empty — nothing would change, so there is nothing to publish.
    pub(in crate::http) unchanged: bool,
}

/// The dry-run behind a node publish: composes the store's effective document with `node_key` set to
/// `node_value` on the Store layer (index 2) and returns the merge patch from the store's current
/// effective document to that candidate. Mints no version and saves nothing — the tree is composed in
/// memory and dropped.
///
/// The candidate is validated with exactly the [`CapabilityValidator`] a real publish uses, so
/// `Err` carries the violations a publish would reject it with — the preview reports them verbatim
/// rather than a bland "invalid". `diff` mirrors the delta an up-to-date store would receive on the
/// next sync: current published effective → candidate effective.
pub(in crate::http) fn preview_config_node(
    state_before: Option<&ConfigTreeState>,
    node_key: &str,
    node_value: serde_json::Value,
) -> Result<ConfigPreview, Vec<String>> {
    preview_config_nodes(
        state_before,
        ConfigLevel::Store,
        &[(node_key.to_owned(), node_value)],
    )
}

/// The same dry-run over *several* nodes at once, which is what a compiled plan hands back.
///
/// Eleven of the thirteen batchable nodes compile to a single `(key, value)`, but the shape
/// [`BatchNodePlan::compile_for`] returns is a list, and a preview that took only the first would
/// quietly under-report a plan that writes two. Setting them all on the Store layer before composing
/// also gives the honest answer for a plan whose nodes interact — the validator sees the candidate
/// the publish would actually write, not one node of it.
///
/// That includes what QR ordering's switch makes follow it: a candidate that sets the switch, the
/// `qr` node or the `channels` list is previewed with the nodes [`crate::qr_ordering::align`] adds,
/// exactly as [`publish_config_nodes_with`] would write them.
///
/// `level` is the layer the publish writes: the Store layer for every batchable node, the Tenant
/// layer for the settings ([ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md)
/// decision 2). QR ordering's alignment, like the publish's, is a Store-layer write's only.
fn preview_config_nodes(
    state_before: Option<&ConfigTreeState>,
    level: ConfigLevel,
    nodes: &[(String, serde_json::Value)],
) -> Result<ConfigPreview, Vec<String>> {
    preview_written(
        state_before,
        level,
        &written_nodes(state_before, level, nodes.to_vec()),
    )
}

/// What a publish of `nodes` on `level` writes: the nodes, and on the Store layer what QR ordering's
/// switch makes follow it.
pub(in crate::http) fn written_nodes(
    state_before: Option<&ConfigTreeState>,
    level: ConfigLevel,
    nodes: Vec<(String, serde_json::Value)>,
) -> Vec<(String, serde_json::Value)> {
    if level == ConfigLevel::Store {
        crate::qr_ordering::align(state_before, nodes)
    } else {
        nodes
    }
}

/// The dry run of writing exactly `nodes` ([`written_nodes`]) on `level`.
fn preview_written(
    state_before: Option<&ConfigTreeState>,
    level: ConfigLevel,
    nodes: &[(String, serde_json::Value)],
) -> Result<ConfigPreview, Vec<String>> {
    StoreDocument::of(state_before).preview(level, nodes)
}

/// A store's document, composed once for however many dry runs are made against it: the console asks for
/// one node, and a check of a chain's pending changes for every node (ADR-0382).
///
/// Layers merge key by key, so a node written on one of them changes that node of the composed document
/// and no other, and only that node is composed and compared again.
pub(in crate::http) struct StoreDocument<'a> {
    state: Option<&'a ConfigTreeState>,
    /// The layers as they stand, merged.
    composed: serde_json::Map<String, serde_json::Value>,
    /// What publishing the layers as they stand would change: nothing, but for a tree whose layers
    /// were written without a version.
    standing: serde_json::Map<String, serde_json::Value>,
    /// Whether the layers as they stand validate, once a dry run has needed it.
    validity: Option<Result<(), Vec<String>>>,
}

impl<'a> StoreDocument<'a> {
    /// Composes the store's layers, all empty when it has no tree yet.
    pub(in crate::http) fn of(state: Option<&'a ConfigTreeState>) -> Self {
        use serde_json::Value;
        let layers: Vec<&Value> =
            state.map_or_else(Vec::new, |state| state.layers.iter().collect());
        let composed = match merge_layers(&layers) {
            Value::Object(composed) => composed,
            _ => serde_json::Map::new(),
        };
        let mut document = Self {
            state,
            composed: serde_json::Map::new(),
            standing: serde_json::Map::new(),
            validity: None,
        };
        for (key, value) in &composed {
            if let Some(patch) = document.change_of(key, value) {
                document.standing.insert(key.clone(), patch);
            }
        }
        if let Some(Value::Object(running)) = document.running() {
            let gone = running.keys().filter(|key| !composed.contains_key(*key));
            let gone: Vec<String> = gone.cloned().collect();
            document
                .standing
                .extend(gone.into_iter().map(|key| (key, Value::Null)));
        }
        document.composed = composed;
        document
    }

    /// The document the store holds, which a sync delta is computed against.
    fn running(&self) -> Option<&'a serde_json::Value> {
        let version = self.state?.history.last()?;
        Some(&version.effective)
    }

    /// What a sync would send for one node that becomes `value`, or `None` when nothing.
    fn change_of(&self, key: &str, value: &serde_json::Value) -> Option<serde_json::Value> {
        match self.running().and_then(|running| running.get(key)) {
            None => Some(value.clone()),
            Some(running) if running == value => None,
            Some(running) => Some(diff(running, value)),
        }
    }

    /// The dry run of writing `nodes` on `level`, its other keys left intact, as the publish does.
    pub(in crate::http) fn preview(
        &mut self,
        level: ConfigLevel,
        nodes: &[(String, serde_json::Value)],
    ) -> Result<ConfigPreview, Vec<String>> {
        use serde_json::Value;
        let written: std::collections::BTreeMap<&String, &Value> =
            nodes.iter().map(|(key, value)| (key, value)).collect();
        let mut patch = self.standing.clone();
        let mut replaced: Vec<(String, Option<Value>)> = Vec::new();
        for (key, value) in written {
            let on = |at: ConfigLevel| {
                if at == level {
                    return Some(value);
                }
                self.state?.layer(at).get(key)
            };
            let parts: Vec<&Value> = ConfigLevel::ORDER.into_iter().filter_map(on).collect();
            let becomes = merge_layers(&parts);
            patch.remove(key);
            if let Some(change) = self.change_of(key, &becomes) {
                patch.insert(key.clone(), change);
            }
            if self.composed.get(key) != Some(&becomes) {
                replaced.push((key.clone(), self.composed.insert(key.clone(), becomes)));
            }
        }
        // The candidate stands in the composed document while it is validated, whole.
        let valid = if replaced.is_empty() {
            self.standing_validity()
        } else {
            let candidate = Value::Object(core::mem::take(&mut self.composed));
            let valid = CapabilityValidator.validate(&candidate);
            if let Value::Object(composed) = candidate {
                self.composed = composed;
            }
            for (key, before) in replaced {
                match before {
                    Some(before) => self.composed.insert(key, before),
                    None => self.composed.remove(&key),
                };
            }
            valid
        };
        valid?;
        let unchanged = patch.is_empty();
        Ok(ConfigPreview {
            from_version_id: self
                .state
                .and_then(|state| state.history.last())
                .map(|version| version.id.to_string()),
            diff: Value::Object(patch),
            unchanged,
        })
    }

    /// Whether the layers as they stand validate, found out once.
    fn standing_validity(&mut self) -> Result<(), Vec<String>> {
        if let Some(known) = &self.validity {
            return known.clone();
        }
        let standing = serde_json::Value::Object(core::mem::take(&mut self.composed));
        let valid = CapabilityValidator.validate(&standing);
        if let serde_json::Value::Object(composed) = standing {
            self.composed = composed;
        }
        self.validity = Some(valid.clone());
        valid
    }
}

// --- The generic publish preview (`/admin/config/preview`, roadmap-v3 F11) -----------------------

/// The collaborators the generic preview needs: the node registry it compiles through, the config
/// trees it diffs against, and the admin/clock every `/admin` route authenticates with.
///
/// No `AuditRecorder`, and that is the point of the route: a preview mints no version, writes
/// nothing and changes nothing, so there is nothing for the trail to record. The permission is
/// still [`ConsolePermission::PublishConfig`] — seeing what a publish *would* do to a store is the
/// same disclosure as doing it, and the compiled document can carry prices. Staff are where that
/// stops being true, so the route redacts them ([`admin_preview_config_node`]).
#[derive(Clone)]
struct ConfigPreviewState<Cfg, A, C> {
    config_trees: Cfg,
    nodes: Vec<Arc<dyn BatchNode>>,
    /// The `settings` node's compile, which is `POST /admin/settings/publish`'s (ADR-0323).
    settings: Arc<dyn SettingsCompile>,
    /// The drafts `draft: true` compiles (ADR-0331 decision 4).
    drafts: DraftNodes,
    admin: A,
    clock: C,
}

/// A `POST /admin/config/preview` body — the same `(node, arguments)` pair a batch publish takes,
/// aimed at one store instead of a cohort.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct PreviewNodeRequest {
    tenant_id: String,
    store_id: String,
    /// Which node to compile: one of the thirteen a batch publish knows, or `settings`, a store's
    /// resolved settings as `POST /admin/settings/publish` would write them (ADR-0323).
    node: String,
    /// That node's own arguments: the single-store publish body minus the `(tenant, store)`.
    /// Nodes compiled from tenant-wide authoring take none, and an object is accepted and ignored.
    #[serde(default)]
    arguments: serde_json::Value,
    /// Compile the store's saved draft of the node instead of `arguments`, which are then ignored.
    /// A store with no draft of the node answers `unchanged: true` (ADR-0331 decision 4).
    #[serde(default)]
    draft: bool,
}

/// What a preview answers with: the node it compiled, and the diff a publish of it would apply.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct NodePreview {
    /// Echoed back so a console that fired several previews can tell the answers apart.
    node: String,
    /// The version the diff is computed against, or `null` when the store has no tree yet.
    #[schema(required = true)]
    from_version_id: Option<String>,
    /// The RFC 7386 merge patch the publish would apply to the store's effective document, with its
    /// staff and prices redacted for the caller's role ([`admin_preview_config_node`]).
    diff: serde_json::Value,
    /// True when nothing would change — there is nothing to publish.
    unchanged: bool,
}

#[utoipa::path(
    post,
    path = "/admin/config/preview",
    extensions(("x-permission" = json!("console.config.publish"))),
    security(("session_cookie" = [])),
    request_body(
        content = PreviewNodeRequest, description = "`tenant_id`, `store_id`, `node` (one of the nodes a batch publish can \
                       compile, or `settings`: the store's saved settings as a settings publish \
                       would write them on its Tenant layer, which takes no arguments), and \
                       `arguments`, that node's own publish body without the tenant and store, \
                       or `draft: true` to compile the store's saved draft of `locale`, \
                       `store_profile`, `channels`, `tender`, `qr`, `vendors` or `capabilities` \
                       instead (no draft answers `unchanged: true`, ADR-0331). Nothing is written",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = NodePreview, description = "What publishing the node would change: `node`; \
                                      `from_version_id`, the version the diff is against, or `null` \
                                      for a store never published to; `diff`, the merge patch \
                                      (RFC 7386) the publish would apply; and `unchanged`. The node \
                                      is compiled by the publish's own code, so the preview cannot \
                                      differ from it. The diff never shows a staff PIN hash; \
                                      shows a name or staff code only to a role holding \
                                      console.people.read; and shows the priced nodes (`menu`, \
                                      `campaigns`, `fees`) only to a role holding \
                                      console.reports.revenue, so Ops, who may publish, is not \
                                      shown prices. `unchanged` is computed before redaction. For \
                                      `settings`, `unchanged: false` means a value saved with \
                                      publish: false (or a store that moved) is not yet live \
                                      there. For `reason_codes`, a tenant with none of its own and \
                                      a store that holds none answers `unchanged: true`: the store \
                                      stays on the framework's set. Not audited"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID, node is not one \
                                      the batch publish knows, or the node's own publish would \
                                      refuse the arguments — with that publish's own words", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "For `settings`: the tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 422, description = "The publish would be refused, with its violations verbatim", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The configuration store or a store the node compiles from is \
                                      unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "config nodes",
)]
/// `POST /admin/config/preview` — what publishing this node to this store *would* change.
///
/// # Why this exists when `/admin/config/campaigns/preview` already did
///
/// It did, for one node out of sixteen. Every other publish button in the console committed
/// blind: the operator pressed **Publish** and found out afterwards, from the store, whether the
/// document was what they meant (roadmap-v3 **F11**). Writing fifteen more preview routes by hand
/// would have been fifteen more chances for a preview to compile its node differently from the
/// publish it previews — a dry run that lies is worse than none.
///
/// So this route compiles through [`BatchNode`], the same registry ADR-0122's batch publish fans
/// out, which delegates to the very `*_nodes` function each single-store route calls. A preview
/// cannot drift from its publish because it is not a second copy of it. The nodes the registry does
/// not carry have no preview here, and deliberately: `locale` and `store_profile` are per-store by
/// definition (ADR-0122 §4), so there is no tenant-wide document to compile.
///
/// # Whom the diff names
///
/// A `permissions` preview carries the store's roster: each member's name, staff code and PIN
/// hash. Publishing that node shows nobody any of them, and `PublishConfig` is Ops's permission
/// too, so the diff gets a config read's treatment ([`config_redacted_for`]): never a PIN hash, and
/// a name or code only for a role holding [`ConsolePermission::ReadPeople`]
/// ([ADR-0158](../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md)). Every
/// node's preview is redacted, not only that one's: a store with layers and no published version
/// has nothing to diff against, so the diff of any node is the whole document, staff included.
///
/// # Whom the diff prices
///
/// A `menu` preview carries the store's price book, and a `campaigns` or `fees` one the promotions'
/// and fees' amounts. `PublishConfig` is Ops's, `ReadRevenue` is not, and the config read already
/// withholds those nodes from Ops (S8) — so the diff withholds them too ([`config_redacted_for`]).
///
/// It is redacted *after* it is computed, never before. Diffing redacted documents would answer
/// `unchanged: true` to a PIN reset or a rename, and an operator told that nothing would change
/// would not publish the change the till is waiting for.
///
/// Mints no version, saves nothing, audits nothing. `422` carries the violations a real publish
/// would refuse the candidate with, verbatim.
async fn admin_preview_config_node<Cfg, A, C>(
    State(state): State<ConfigPreviewState<Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<PreviewNodeRequest>,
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
    let (tenant_id, store_id) = match parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &request.store_id),
    ]) {
        Ok([tenant_id, store_id]) => (TenantId::new(tenant_id), StoreId::new(store_id)),
        Err(refusal) => return refusal,
    };
    if request.node == SETTINGS_NODE {
        return preview_settings(&state, (tenant_id, store_id), context.admin.role).await;
    }
    if request.draft {
        return preview_draft(
            &state,
            (tenant_id, store_id),
            request.node,
            context.admin.role,
        )
        .await;
    }
    let Some(node) = state
        .nodes
        .iter()
        .find(|candidate| candidate.key() == request.node)
    else {
        return unknown_batch_node(&state.nodes, &request.node);
    };

    match nothing_to_publish(&state.config_trees, (tenant_id, store_id), node.as_ref()).await {
        Ok(true) => return nothing_waiting(&state, (tenant_id, store_id), request.node).await,
        Ok(false) => {}
        Err(refusal) => return refusal,
    }

    // Compile exactly as the publish would: plan the tenant-wide half, then the store's own. Both
    // refusals are the publish's own words — an unpublishable instruction should read the same
    // whether it was discovered by previewing or by pressing the button.
    let plan = match node.plan(tenant_id, &request.arguments).await {
        Ok(plan) => plan,
        Err(refusal) => return refusal,
    };
    let mut compiled = match plan.compile_for(store_id).await {
        Ok(compiled) => compiled,
        Err(refusal) => return refusal,
    };

    let loaded = match load_tree_for_write(&state.config_trees, tenant_id, store_id).await {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    // And what rides along with it, as the publish composes it on this tree: a menu's `fees`.
    let _left_behind = plan.compose_on(store_id, loaded.state.as_ref(), &mut compiled);
    preview_response(
        request.node,
        preview_config_nodes(loaded.state.as_ref(), ConfigLevel::Store, &compiled),
        context.admin.role,
    )
}

/// Whether neither the tenant has authored anything of `node` nor the store's layers hold it, for a
/// node whose publish refuses an empty list: there is no change to show, and none was refused. A store
/// that still holds a list the tenant has since emptied is not that, and gets the publish's refusal.
async fn nothing_to_publish<Cfg>(
    config_trees: &Cfg,
    (tenant_id, store_id): (TenantId, StoreId),
    node: &dyn BatchNode,
) -> Result<bool, Response>
where
    Cfg: ConfigTreeStore,
{
    if !node.nothing_authored(tenant_id).await? {
        return Ok(false);
    }
    let loaded = load_tree_for_write(config_trees, tenant_id, store_id).await?;
    Ok(!loaded.state.is_some_and(|tree| {
        tree.layers
            .iter()
            .any(|layer| layer.get(node.key()).is_some())
    }))
}

/// A `draft: true` preview: the store's draft of `node` compiled by the node's own code and diffed
/// against what the store runs, or `unchanged: true` when it has no draft (ADR-0331 decision 4).
async fn preview_draft<Cfg, A, C>(
    state: &ConfigPreviewState<Cfg, A, C>,
    (tenant_id, store_id): (TenantId, StoreId),
    node: String,
    role: crate::auth::admin::AdminRole,
) -> Response
where
    Cfg: ConfigTreeStore,
{
    let body = match draft_arguments(state, (tenant_id, store_id), &node).await {
        Ok(Some(body)) => body,
        Ok(None) => return nothing_waiting(state, (tenant_id, store_id), node).await,
        Err(refusal) => return refusal,
    };
    let Some(compile) = state.drafts.compile_of(&node) else {
        return nothing_waiting(state, (tenant_id, store_id), node).await;
    };
    let compiled = match compile.compile(tenant_id, store_id, &body).await {
        Ok(compiled) => compiled,
        Err(refusal) => return refusal,
    };
    let loaded = match load_tree_for_write(&state.config_trees, tenant_id, store_id).await {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    preview_response(
        node,
        preview_config_nodes(loaded.state.as_ref(), ConfigLevel::Store, &compiled),
        role,
    )
}

/// The body of the store's draft of `node`, or `None` when it has none; a `400` for a node no draft
/// is kept for.
async fn draft_arguments<Cfg, A, C>(
    state: &ConfigPreviewState<Cfg, A, C>,
    (tenant_id, store_id): (TenantId, StoreId),
    node: &str,
) -> Result<Option<serde_json::Value>, Response> {
    if !is_draft_node(node) {
        return Err(pos_cloud_api::response::api_error_with_details(
            pos_proto::ErrorStatus::InvalidArgument,
            format!("{node} is not a node a draft is kept for"),
            &[("node", "INVALID_ENUM_VALUE")],
        ));
    }
    let drafts = state
        .drafts
        .store()
        .list(tenant_id, store_id)
        .await
        .map_err(|error| drafts_unavailable(&error))?;
    Ok(drafts
        .into_iter()
        .find(|draft| draft.node == node)
        .map(|draft| draft.body))
}

/// A preview of a node with nothing waiting, neither a draft nor anything authored: nothing would change.
async fn nothing_waiting<Cfg, A, C>(
    state: &ConfigPreviewState<Cfg, A, C>,
    (tenant_id, store_id): (TenantId, StoreId),
    node: String,
) -> Response
where
    Cfg: ConfigTreeStore,
{
    let loaded = match load_tree_for_write(&state.config_trees, tenant_id, store_id).await {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    let from_version_id = loaded
        .state
        .as_ref()
        .and_then(|tree| tree.history.last())
        .map(|version| version.id.to_string());
    (
        StatusCode::OK,
        Json(NodePreview {
            node,
            from_version_id,
            diff: serde_json::Value::Object(serde_json::Map::new()),
            unchanged: true,
        }),
    )
        .into_response()
}

/// The node the preview compiles through the settings publish rather than the batch registry: its
/// nodes go on the Tenant layer, which no batchable node writes.
const SETTINGS_NODE: &str = "settings";

/// The `settings` node's preview: what `POST /admin/settings/publish` would write at the store,
/// compiled by the publish's own code and composed on its Tenant layer
/// ([ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md) decision 2).
async fn preview_settings<Cfg, A, C>(
    state: &ConfigPreviewState<Cfg, A, C>,
    (tenant_id, store_id): (TenantId, StoreId),
    role: crate::auth::admin::AdminRole,
) -> Response
where
    Cfg: ConfigTreeStore,
{
    let loaded = match load_tree_for_write(&state.config_trees, tenant_id, store_id).await {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    let plan = match state.settings.plan(tenant_id).await {
        Ok(plan) => plan,
        Err(refusal) => return refusal,
    };
    let compiled = match plan.compile(store_id, loaded.state.as_ref()).await {
        Ok(compiled) => compiled,
        Err(refusal) => return refusal,
    };
    preview_response(
        SETTINGS_NODE.to_owned(),
        preview_config_nodes(loaded.state.as_ref(), ConfigLevel::Tenant, &compiled),
        role,
    )
}

/// The `200` with the preview, redacted for `role` after it is computed, or the `422` with the
/// violations a publish would refuse it with.
fn preview_response(
    node: String,
    preview: Result<ConfigPreview, Vec<String>>,
    role: crate::auth::admin::AdminRole,
) -> Response {
    match preview {
        Ok(preview) => (
            StatusCode::OK,
            Json(NodePreview {
                node,
                from_version_id: preview.from_version_id,
                diff: config_redacted_for(&preview.diff, role),
                unchanged: preview.unchanged,
            }),
        )
            .into_response(),
        Err(violations) => unprocessable_violations(&violations),
    }
}

/// The one-route router for the generic preview. Separate from the publish routers because it holds
/// the node registry and none of them do — and because a route that writes nothing should not be
/// reachable only through a state that carries an audit recorder.
///
/// `settings` compiles the `settings` node, a store's saved settings as a settings publish would
/// write them ([`crate::http::settings_compile`], ADR-0323 decision 2).
pub fn config_preview_router<Cfg, A, C>(
    config_trees: Cfg,
    nodes: Vec<Arc<dyn BatchNode>>,
    settings: Arc<dyn SettingsCompile>,
    drafts: DraftNodes,
    admin: A,
    clock: C,
) -> Router
where
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/config/preview",
            post(admin_preview_config_node::<Cfg, A, C>),
        )
        .with_state(ConfigPreviewState {
            config_trees,
            nodes,
            settings,
            drafts,
            admin,
            clock,
        })
}

#[cfg(test)]
mod tests {
    use pos_proto::ids::ConfigVersionId;
    use pos_proto::ulid::Ulid;
    use serde_json::{Value, json};

    use super::{CapabilityValidator, ConfigLevel, ConfigTreeState, StoreDocument};
    use crate::config_tree::merge::{diff, merge_layers};
    use crate::config_tree::validate::ConfigValidator as _;

    /// A tree whose current version is `running`.
    fn tree(layers: [Value; 4], running: &Value) -> ConfigTreeState {
        let mut tree: ConfigTreeState = serde_json::from_value(json!({
            "layers": [{}, {}, {}, {}],
            "history": [{ "id": ConfigVersionId::new(Ulid::from_u128(1)).to_string(), "effective": running }],
            "k": 20
        }))
        .expect("a tree");
        tree.layers = layers;
        tree
    }

    /// The dry run in one piece: the whole candidate composed anew and compared with what the store runs.
    fn whole(
        state: &ConfigTreeState,
        at: usize,
        nodes: &[(String, Value)],
    ) -> Result<Value, Vec<String>> {
        let mut layers = state.layers.clone();
        for (key, value) in nodes {
            layers[at][key] = value.clone();
        }
        let candidate = merge_layers(&[&layers[0], &layers[1], &layers[2], &layers[3]]);
        CapabilityValidator.validate(&candidate)?;
        let running = &state.history.last().expect("a version").effective;
        Ok(diff(running, &candidate))
    }

    /// Dry runs against one composed document answer what composing the whole of it for each would, in
    /// whatever order they are made.
    #[test]
    fn a_dry_run_against_a_composed_document_is_the_whole_one() {
        let layers = [
            json!({ "qr": { "enabled": false, "poll": 3 }, "shift": { "a": 1 } }),
            json!({ "shift": { "b": 2 } }),
            json!({ "tax": { "rates": [] }, "shift": { "a": 5 }, "floor": { "areas": [1, 2] } }),
            json!({ "tax": { "till": true } }),
        ];
        let runs = merge_layers(&layers.each_ref());
        // One the layers left behind, one they gained, and one they changed, without a version.
        let mut drifted = runs.clone();
        drifted["gone"] = json!(1);
        drifted["floor"] = json!({ "areas": [1], "old": true });
        drifted.as_object_mut().expect("an object").remove("qr");
        let node = |key: &str, value: Value| (key.to_owned(), value);
        let writes = [
            (2, vec![node("tax", json!({ "rates": [] }))]),
            (2, vec![node("tax", json!({ "rates": [8] }))]),
            (
                2,
                vec![
                    node("shift", json!({ "a": null })),
                    node("new", json!({ "x": { "y": 1 } })),
                ],
            ),
            (
                0,
                vec![node("shift", json!({ "a": 9 })), node("qr", json!("off"))],
            ),
            (0, vec![node("tax", json!({ "rates": [1], "till": false }))]),
            // Refused by the validator, and the document is as it was afterwards.
            (
                2,
                vec![node("revoked_devices", json!({ "device_idz": [] }))],
            ),
            (2, vec![node("floor", json!({ "areas": [1], "old": true }))]),
        ];
        let mut refused = 0;
        for running in [runs, drifted, json!({})] {
            let state = tree(layers.clone(), &running);
            let mut document = StoreDocument::of(Some(&state));
            for (at, nodes) in writes.iter().chain(&writes) {
                let answer = document.preview(ConfigLevel::ORDER[*at], nodes);
                let expected = whole(&state, *at, nodes);
                refused += usize::from(expected.is_err());
                if let Ok(preview) = &answer {
                    assert_eq!(preview.unchanged, preview.diff == json!({}));
                }
                assert_eq!(answer.map(|preview| preview.diff), expected, "{nodes:?}");
            }
        }
        assert_eq!(refused, 6, "the refusal is one of the cases");
    }
}
