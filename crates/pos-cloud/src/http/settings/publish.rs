// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/settings/publish`: a tenant's settings published to the stores they reach.

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{parse_ulid_fields, to_its_end};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};

use super::{SettingsState, publish_results_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::{ConfigLevel, ConfigTreeState, ConfigTreeStore};
use crate::http::setting_refusal::ConfirmCheck;
use crate::http::{load_tree_for_write, publish_nodes};
use crate::registry::RegistryStore;
use crate::settings::SettingsStore;
use crate::store_groups::StoreGroupStore;
use pos_cloud_api::response::StoresPublished;
use pos_cloud_config::package_pin::{
    ContentChange, Pin, SettingsPackages, StoreReleases as _, WaitReason, compile, pinned_version,
    with_content,
};
use pos_cloud_config::packages::PackageStore as _;
use pos_cloud_config::route::stores_named;
// Moved to pos-cloud-config; imported here, so the settings routes keep reaching it.
pub(in crate::http) use pos_cloud_config::route::TenantLayout;

/// A `POST /admin/settings/publish` body: the tenant, and one store, several, or without either,
/// every store.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
pub(super) struct PublishSettingsRequest {
    tenant_id: String,
    #[serde(default)]
    store_id: Option<String>,
    /// Several stores, in one publish. Not with `store_id`.
    #[serde(default)]
    store_ids: Option<Vec<String>>,
}

#[utoipa::path(
    post,
    path = "/admin/settings/publish",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    request_body(
        content = PublishSettingsRequest, description = "The tenant, and optionally one store in `store_id` or several in `store_ids`. \
                       Without either, every store of the tenant is republished. The publish runs \
                       to its end when the caller goes away",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = StoresPublished<SettingPublishResult>, description = "Each store's resolved settings republished, with the same \
                                      per-store outcomes as a write"),
        (status = 400, description = "tenant_id, store_id or a store_ids entry is not a ULID, \
                                      store_ids is empty, or both were sent", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `POST /admin/settings/publish` — republishes the settings of one store, of several, or of every
/// store of the tenant.
///
/// A write republishes every store it reaches by itself. What it cannot see is a store that moved:
/// a store given another brand, or added to or removed from a store group, keeps the values it was
/// last published until this runs for it, as a group's batch publish works
/// ([ADR-0122](../../../docs/adr/0122-a-store-group-is-a-delivery-cohort.md)).
pub(super) async fn admin_publish_settings<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<PublishSettingsRequest>,
) -> Response
where
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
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
    let tenant_id = match parse_ulid_fields([("tenant_id", &request.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let layout = match TenantLayout::load(
        &state.registry,
        &state.groups,
        &state.config_trees,
        tenant_id,
    )
    .await
    {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let stores = match stores_named(
        request.store_id.as_deref(),
        request.store_ids.as_deref(),
        &layout.stores,
    ) {
        Ok(stores) => stores,
        Err(refusal) => return refusal,
    };
    to_its_end(async move {
        let results = publish_settings_to(&state, tenant_id, &layout, &stores).await;
        audit_action(
            &state.audit,
            &state.clock,
            &context,
            Some(tenant_id),
            "setting.publish",
            "tenant",
            &tenant_id.to_string(),
            None,
            Some(serde_json::json!({ "stores": stores.len() })),
        )
        .await;
        publish_results_response(&results)
    })
    .await
}

/// How one store's settings publish went, as its token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub(super) enum SettingPublishOutcome {
    /// The store's settings were written in a new version.
    #[serde(rename = "SETTING_PUBLISH_APPLIED")]
    Applied,
    /// The store already ran these settings; no version was made.
    #[serde(rename = "SETTING_PUBLISH_UNCHANGED")]
    Unchanged,
    /// The publish could not be written; it is retried with `POST /admin/settings/publish`.
    #[serde(rename = "SETTING_PUBLISH_FAILED")]
    Failed,
    /// The value was saved and not published: the write asked for `publish: false`. The store runs
    /// what it ran until a settings publish reaches it
    /// ([ADR-0323](../../../../../docs/adr/0323-settings-are-authored-then-published.md) decision 1).
    #[serde(rename = "SETTING_PUBLISH_HELD")]
    Held,
}

/// How one store's settings publish went.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(super) struct SettingPublishResult {
    pub(super) store_id: String,
    /// How it went.
    pub(super) outcome: SettingPublishOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub(super) config_version_id: Option<String>,
}

impl SettingPublishResult {
    /// Each store a write saved for and published nothing to
    /// ([ADR-0323](../../../../../docs/adr/0323-settings-are-authored-then-published.md) decision 1).
    pub(super) fn held(stores: &[StoreId]) -> Vec<Self> {
        stores
            .iter()
            .map(|store_id| Self {
                store_id: store_id.to_string(),
                outcome: SettingPublishOutcome::Held,
                config_version_id: None,
            })
            .collect()
    }
}

/// Republishes each store's resolved settings onto its Tenant layer.
///
/// One store failing does not stop the others: each answers for itself, and a failed one is
/// retried with `POST /admin/settings/publish`. A store whose layer already holds what it resolves
/// to is not given a new version, so a write that changes nothing for a store does not make its
/// tills reload.
///
/// The values are read once, before the stores are written. Two writes racing for one store can
/// therefore leave it holding the earlier write's picture until its next publish; the values
/// themselves are stored correctly, and `POST /admin/settings/publish` brings the store level.
pub(super) async fn publish_settings_to<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    layout: &TenantLayout,
    stores: &[StoreId],
) -> Vec<SettingPublishResult>
where
    St: SettingsStore + SettingsPackages,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let values = match state.settings.list(tenant_id).await {
        Ok(values) => values,
        Err(error) => {
            tracing::error!(%error, "the settings store could not be read for a settings publish");
            return stores
                .iter()
                .map(|store_id| SettingPublishResult {
                    store_id: store_id.to_string(),
                    outcome: SettingPublishOutcome::Failed,
                    config_version_id: None,
                })
                .collect();
        }
    };
    let mut results = Vec::with_capacity(stores.len());
    // Stores left with the permissions switch and no people node beside it, counted and never
    // named ([`crate::settings::switch_without_people`]).
    let mut switch_only = 0_usize;
    for store_id in stores {
        let compiled =
            StoreSettings::compile(&state.settings, tenant_id, layout, &values, *store_id).await;
        let published = publish_settings_to_store(state, tenant_id, *store_id, &compiled).await;
        if published.switch_without_people {
            switch_only = switch_only.saturating_add(1);
        }
        results.push(match published.version {
            Ok(Some(version)) => SettingPublishResult {
                store_id: store_id.to_string(),
                outcome: SettingPublishOutcome::Applied,
                config_version_id: Some(version.to_string()),
            },
            Ok(None) => SettingPublishResult {
                store_id: store_id.to_string(),
                outcome: SettingPublishOutcome::Unchanged,
                config_version_id: None,
            },
            Err(()) => SettingPublishResult {
                store_id: store_id.to_string(),
                outcome: SettingPublishOutcome::Failed,
                config_version_id: None,
            },
        });
    }
    if switch_only > 0 {
        tracing::warn!(
            stores = switch_only,
            "the permissions switch reached stores with no people node beside it: an edge from \
             0.14.1 on keeps its roster there, and an older one empties it until the store's \
             people are published (ADR-0158, ADR-0160)"
        );
    }
    results
}

/// What one store's settings publish did.
struct StorePublish {
    /// The new version, `None` when the layer already held the store's settings, or `Err` when the
    /// store could not be read or refused the write.
    version: Result<Option<ConfigVersionId>, ()>,
    /// Whether the store is left with the permissions switch and no people node beside it.
    switch_without_people: bool,
}

/// What a settings publish writes at one store: its resolved values and what happens to its
/// package content, compiled before its tree is read.
///
/// The publish and `POST /admin/config/preview`'s `settings` node both compile through this, so
/// the preview cannot drift from the publish
/// ([ADR-0323](../../../../../docs/adr/0323-settings-are-authored-then-published.md) decision 2).
pub(super) struct StoreSettings {
    resolved: Vec<crate::settings::ResolvedSetting>,
    change: ContentChange,
}

impl StoreSettings {
    /// Compiles `store_id`'s settings from the tenant's `values`, resolved where the store sits in
    /// `layout`. A store the layout does not place resolves to the defaults.
    pub(super) async fn compile<St: SettingsPackages>(
        settings: &St,
        tenant_id: TenantId,
        layout: &TenantLayout,
        values: &[crate::settings::SettingValue],
        store_id: StoreId,
    ) -> Self {
        let resolved = layout
            .placement(store_id)
            .map(|placement| crate::settings::resolve_for_store(values, &placement))
            .unwrap_or_default();
        let change = content_change(settings, tenant_id, store_id, &resolved).await;
        Self { resolved, change }
    }

    /// The nodes the publish writes on `tree`'s Tenant layer.
    pub(super) fn nodes_on(
        &self,
        tree: Option<&ConfigTreeState>,
    ) -> Vec<(String, serde_json::Value)> {
        let layer = tree.map_or(serde_json::Value::Null, |tree| {
            tree.layer(ConfigLevel::Tenant).clone()
        });
        with_content(
            crate::settings::tenant_layer_nodes(&layer, &self.resolved),
            &self.change,
        )
    }
}

/// Writes one store's compiled settings onto its Tenant layer: the new version, or `None` when the
/// layer already holds them.
#[expect(
    clippy::result_large_err,
    reason = "the composing closure's Err is an axum Response by design — the shape every other \
              node publish's closure carries — and this closure never takes the Err branch"
)]
async fn publish_settings_to_store<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    store_id: StoreId,
    compiled: &StoreSettings,
) -> StorePublish
where
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let Ok(loaded) = load_tree_for_write(&state.config_trees, tenant_id, store_id).await else {
        tracing::error!(%store_id, "a store's configuration could not be read for a settings publish");
        return StorePublish {
            version: Err(()),
            switch_without_people: false,
        };
    };
    let tree = loaded.state.as_ref();
    let nodes = compiled.nodes_on(tree);
    let switch_without_people = crate::settings::switch_without_people(
        &nodes,
        tree.map_or(&serde_json::Value::Null, |tree| {
            tree.layer(ConfigLevel::Store)
        }),
    );
    let layer = tree.map(|tree| tree.layer(ConfigLevel::Tenant));
    if nodes
        .iter()
        .all(|(node, value)| layer.and_then(|layer| layer.get(node)) == Some(value))
    {
        return StorePublish {
            version: Ok(None),
            switch_without_people,
        };
    }
    let version = match publish_nodes(
        &state.config_trees,
        &state.clock,
        (tenant_id, store_id, ConfigLevel::Tenant),
        ConfirmCheck::SettingsRepublish,
        |tree| Ok(compiled.nodes_on(tree)),
    )
    .await
    {
        Ok(version) => Ok(Some(version)),
        Err(_refused) => {
            tracing::warn!(%store_id, "a store's configuration refused a settings publish");
            Err(())
        }
    };
    StorePublish {
        version,
        switch_without_people,
    }
}

/// What a publish does with the store's package content: the pinned version's, when the store's
/// reported release meets it; none, when nothing is pinned; and otherwise what the store runs
/// (ADR-0189 decisions 3 and 5).
pub(super) async fn content_change<St: SettingsPackages>(
    settings: &St,
    tenant_id: TenantId,
    store_id: StoreId,
    resolved: &[crate::settings::ResolvedSetting],
) -> ContentChange {
    let pin = pinned_version(resolved);
    let Pin::Version(version_id) = pin else {
        return compile(pin, None, None);
    };
    let version = settings.packages().get_version(tenant_id, version_id).await;
    let installed = settings
        .releases()
        .installed_release(tenant_id, store_id)
        .await;
    match (version, installed) {
        (Ok(version), Ok(installed)) => compile(pin, version.as_ref(), installed.as_deref()),
        (Err(error), _) => {
            tracing::error!(%error, %store_id, "the package store could not be read for a publish");
            ContentChange::Keep(WaitReason::Unreadable)
        }
        (_, Err(error)) => {
            tracing::error!(%error, %store_id, "a store's release could not be read for a publish");
            ContentChange::Keep(WaitReason::Unreadable)
        }
    }
}

#[cfg(test)]
mod outcome_tests {
    //! The outcome serialises as the token it replaced.

    use super::SettingPublishOutcome;

    #[test]
    fn each_outcome_is_its_token() {
        let tokens = [
            (SettingPublishOutcome::Applied, "SETTING_PUBLISH_APPLIED"),
            (
                SettingPublishOutcome::Unchanged,
                "SETTING_PUBLISH_UNCHANGED",
            ),
            (SettingPublishOutcome::Failed, "SETTING_PUBLISH_FAILED"),
            (SettingPublishOutcome::Held, "SETTING_PUBLISH_HELD"),
        ];
        for (outcome, token) in tokens {
            assert_eq!(
                serde_json::to_value(outcome).expect("json"),
                serde_json::json!(token)
            );
        }
    }
}
