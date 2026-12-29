// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store's saved, unpublished node bodies
//! ([ADR-0331](../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).
//!
//! One draft per `(tenant, store, node)`, for the eight form-driven nodes in [`DRAFT_NODES`]
//! (`origins` the eighth, [ADR-0343](../../../docs/adr/0343-origins-is-the-eighth-node-a-store-keeps-a-draft-of.md)). A
//! draft holds the node route's request body without the tenant and store, the newest version that
//! wrote the node when it was saved, and who saved it when. Saving again replaces it. Nothing here
//! publishes: a draft becomes a config version only through the node's own publish.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use axum::response::IntoResponse as _;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use pos_proto::time::Timestamp;
use serde::{Deserialize, Serialize};
use store_postgres::PostgresConfigDrafts;

use crate::config_tree::ConfigTreeStore;
use crate::publish::check_store_nodes;
use crate::route::config_store_error_response;

/// The nodes a draft may be saved for: the Store-layer nodes a console form writes whole
/// (ADR-0331 context). Any other node is refused before it reaches the store.
pub const DRAFT_NODES: [&str; 8] = [
    "locale",
    "store_profile",
    "channels",
    "tender",
    "qr",
    "vendors",
    "capabilities",
    "origins",
];

/// Whether `node` is one a draft may be saved for.
#[must_use]
pub fn is_draft_node(node: &str) -> bool {
    DRAFT_NODES.contains(&node)
}

/// One saved, unpublished node body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ConfigDraft {
    /// The node, one of [`DRAFT_NODES`].
    pub node: String,
    /// The node route's request body without `tenant_id`, `store_id` and `publish`.
    pub body: serde_json::Value,
    /// The top-level config keys the body compiles to: the node itself, or each flag for
    /// `capabilities`. Staleness is read from these keys' versions.
    pub node_keys: Vec<String>,
    /// The newest version that wrote any of the node's keys when the draft was saved, or `null`
    /// when none had. A later one makes the draft stale (ADR-0331 decision 5).
    #[schema(value_type = Option<String>, required = true)]
    pub base_version_id: Option<ConfigVersionId>,
    /// The admin who saved it, by id.
    pub saved_by: String,
    /// When it was saved.
    #[schema(value_type = String, format = DateTime)]
    pub save_time: Timestamp,
}

/// A failure of the draft store itself: the database is unreachable, a row could not be decoded,
/// or the in-memory store is full.
#[derive(Debug, thiserror::Error)]
#[error("the config draft store failed: {0}")]
pub struct ConfigDraftsError(String);

impl ConfigDraftsError {
    /// Wraps a message, for the server's log.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// What every [`ConfigDrafts`] method returns.
pub type DraftsFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ConfigDraftsError>> + Send + 'a>>;

/// Persists and reads a store's drafts, behind an object-safe seam the node routes share.
///
/// Every method is tenant-scoped; the PostgreSQL table is RLS-isolated by tenant like every other
/// config table.
pub trait ConfigDrafts: Send + Sync {
    /// A store's drafts, in node order.
    fn list(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, Vec<ConfigDraft>>;

    /// Saves a draft, replacing the one for the same node at the same store.
    fn put<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, ()>;

    /// Removes one node's draft, and says whether there was one. Removing one that is not there is
    /// not an error.
    fn delete<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        node: &'a str,
    ) -> DraftsFuture<'a, bool>;

    /// Removes `draft` while it is still the one saved for its node, and says whether it did: a publish lets
    /// go of what it published, and never of a draft somebody saved meanwhile.
    fn delete_saved<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, bool>;

    /// Removes every draft of a store, as its archive does (ADR-0331 decision 7), and says how many
    /// there were.
    fn delete_store(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, u64>;
}

/// The newest of the versions that last wrote one of `keys`, from a store's per-node versions
/// (`ConfigTreeStore::node_versions`), or `None` when none of them was ever written. A draft saved
/// at one answer is stale when the answer moves (ADR-0331 decision 5).
#[must_use]
pub fn newest_version_of(
    node_versions: Option<&BTreeMap<String, ConfigVersionId>>,
    keys: &[String],
) -> Option<ConfigVersionId> {
    let versions = node_versions?;
    keys.iter()
        .filter_map(|key| versions.get(key).copied())
        .max()
}

/// The `503` a draft-store failure answers with; the cause goes to the server's log only.
#[must_use]
pub fn drafts_unavailable(error: &ConfigDraftsError) -> axum::response::Response {
    tracing::error!(%error, "the config draft store failed");
    pos_cloud_api::response::service_unavailable("configuration drafts")
}

/// The newest version that wrote any of `keys` at a store, as the store reads now.
///
/// # Errors
///
/// The `503` to answer when the config-tree store could not be read.
pub async fn base_version<Cfg: ConfigTreeStore + Sync>(
    config_trees: &Cfg,
    tenant: TenantId,
    store: StoreId,
    keys: &[String],
) -> Result<Option<ConfigVersionId>, axum::response::Response> {
    let versions = config_trees
        .node_versions(tenant, store)
        .await
        .map_err(|error| config_store_error_response(&error))?;
    Ok(newest_version_of(versions.as_ref(), keys))
}

/// Saves `body` as `node`'s draft at a store after every check a publish of `nodes` (what `body`
/// compiles to) would run, and answers the draft saved (ADR-0331 decision 2). Publishes nothing and
/// audits nothing: the route records its own `config.<node>.save`.
///
/// # Errors
///
/// The publish's own refusal, or a `503` when a store could not be read or written.
pub async fn save_draft<Cfg, C>(
    (config_trees, clock, drafts): (&Cfg, &C, &dyn ConfigDrafts),
    (tenant, store): (TenantId, StoreId),
    node: &str,
    body: serde_json::Value,
    nodes: Vec<(String, serde_json::Value)>,
    saved_by: &str,
) -> Result<ConfigDraft, axum::response::Response>
where
    Cfg: ConfigTreeStore + Sync,
    C: ClockSource,
{
    let node_keys: Vec<String> = nodes.iter().map(|(key, _)| key.clone()).collect();
    check_store_nodes(config_trees, clock, tenant, store, nodes).await?;
    let draft = ConfigDraft {
        node: node.to_owned(),
        body,
        base_version_id: base_version(config_trees, tenant, store, &node_keys).await?,
        node_keys,
        saved_by: saved_by.to_owned(),
        save_time: clock.now(),
    };
    drafts
        .put(tenant, store, &draft)
        .await
        .map_err(|error| drafts_unavailable(&error))?;
    Ok(draft)
}

/// Saves a node's draft for a `PUT` that sent `publish: false`, audits it as
/// `config.<node>.save` with `published: false`, and answers `202` with the draft (ADR-0331
/// decisions 2 and 6). `nodes` is what `body` compiles to.
pub async fn save_node_draft<Cfg, C>(
    (config_trees, clock, drafts, audit): (
        &Cfg,
        &C,
        &dyn ConfigDrafts,
        &Arc<dyn pos_cloud_api::audit::AuditRecorder>,
    ),
    context: &pos_cloud_api::auth::admin::AdminContext,
    (tenant_id, store_id): (TenantId, StoreId),
    node: &str,
    body: serde_json::Value,
    nodes: Vec<(String, serde_json::Value)>,
) -> axum::response::Response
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
    pos_cloud_api::console::audit_action(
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
    (axum::http::StatusCode::ACCEPTED, axum::Json(draft)).into_response()
}

/// The most drafts the in-memory store holds across every tenant.
pub const IN_MEMORY_DRAFTS: usize = 10_000;

/// The in-memory rows, keyed by tenant, store and node.
type DraftRows = BTreeMap<(TenantId, StoreId, String), ConfigDraft>;

/// The drafts in memory, for tests and for code that runs without a database. Holds at most
/// [`IN_MEMORY_DRAFTS`] rows.
#[derive(Clone, Debug, Default)]
pub struct InMemoryConfigDrafts {
    rows: Arc<Mutex<DraftRows>>,
}

impl InMemoryConfigDrafts {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn rows(&self) -> std::sync::MutexGuard<'_, DraftRows> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ConfigDrafts for InMemoryConfigDrafts {
    fn list(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, Vec<ConfigDraft>> {
        let found = self
            .rows()
            .iter()
            .filter(|((t, s, _), _)| *t == tenant && *s == store)
            .map(|(_, draft)| draft.clone())
            .collect();
        Box::pin(async move { Ok(found) })
    }

    fn put<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, ()> {
        let outcome = {
            let mut rows = self.rows();
            let key = (tenant, store, draft.node.clone());
            if rows.len() >= IN_MEMORY_DRAFTS && !rows.contains_key(&key) {
                Err(ConfigDraftsError::new(format!(
                    "the in-memory draft store holds at most {IN_MEMORY_DRAFTS} drafts"
                )))
            } else {
                rows.insert(key, draft.clone());
                Ok(())
            }
        };
        Box::pin(async move { outcome })
    }

    fn delete<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        node: &'a str,
    ) -> DraftsFuture<'a, bool> {
        let removed = self
            .rows()
            .remove(&(tenant, store, node.to_owned()))
            .is_some();
        Box::pin(async move { Ok(removed) })
    }

    fn delete_saved<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, bool> {
        let key = (tenant, store, draft.node.clone());
        let removed = {
            let mut rows = self.rows();
            rows.get(&key) == Some(draft) && rows.remove(&key).is_some()
        };
        Box::pin(async move { Ok(removed) })
    }

    fn delete_store(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, u64> {
        let removed = {
            let mut rows = self.rows();
            let before = rows.len();
            rows.retain(|(t, s, _), _| !(*t == tenant && *s == store));
            before - rows.len()
        };
        Box::pin(async move { Ok(u64::try_from(removed).unwrap_or(u64::MAX)) })
    }
}

/// A database failure as the draft store's error.
fn store_error(error: &pos_ports::PortError) -> ConfigDraftsError {
    ConfigDraftsError::new(error.to_string())
}

/// A draft as its row holds it.
fn encoded(draft: &ConfigDraft) -> Result<String, ConfigDraftsError> {
    serde_json::to_string(draft)
        .map_err(|error| ConfigDraftsError::new(format!("could not serialize a draft: {error}")))
}

impl ConfigDrafts for PostgresConfigDrafts {
    fn list(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, Vec<ConfigDraft>> {
        Box::pin(async move {
            let docs = self
                .fetch(&tenant.to_string(), &store.to_string())
                .await
                .map_err(|error| store_error(&error))?;
            docs.iter()
                .map(|doc| {
                    serde_json::from_str(doc).map_err(|error| {
                        ConfigDraftsError::new(format!(
                            "a stored draft could not be decoded: {error}"
                        ))
                    })
                })
                .collect()
        })
    }

    fn put<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, ()> {
        Box::pin(async move {
            let json = encoded(draft)?;
            self.upsert(&tenant.to_string(), &store.to_string(), &draft.node, &json)
                .await
                .map_err(|error| store_error(&error))
        })
    }

    fn delete<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        node: &'a str,
    ) -> DraftsFuture<'a, bool> {
        Box::pin(async move {
            PostgresConfigDrafts::delete(self, &tenant.to_string(), &store.to_string(), node)
                .await
                .map_err(|error| store_error(&error))
        })
    }

    fn delete_saved<'a>(
        &'a self,
        tenant: TenantId,
        store: StoreId,
        draft: &'a ConfigDraft,
    ) -> DraftsFuture<'a, bool> {
        Box::pin(async move {
            let (tenant, store) = (tenant.to_string(), store.to_string());
            let json = encoded(draft)?;
            PostgresConfigDrafts::delete_saved(self, &tenant, &store, &draft.node, &json)
                .await
                .map_err(|error| store_error(&error))
        })
    }

    fn delete_store(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, u64> {
        Box::pin(async move {
            PostgresConfigDrafts::delete_store(self, &tenant.to_string(), &store.to_string())
                .await
                .map_err(|error| store_error(&error))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pos_proto::ulid::Ulid;

    fn version(n: u128) -> ConfigVersionId {
        ConfigVersionId::new(Ulid::from_u128(n))
    }

    #[test]
    fn the_base_is_the_newest_version_of_the_draft_keys_only() {
        let versions: BTreeMap<String, ConfigVersionId> = [
            ("tips_enabled".to_owned(), version(3)),
            ("tabs_enabled".to_owned(), version(5)),
            ("menu".to_owned(), version(9)),
        ]
        .into_iter()
        .collect();
        let keys = ["tips_enabled".to_owned(), "tabs_enabled".to_owned()];
        assert_eq!(newest_version_of(Some(&versions), &keys), Some(version(5)));
        assert_eq!(newest_version_of(Some(&versions), &["qr".to_owned()]), None);
        assert_eq!(newest_version_of(None, &keys), None);
    }

    #[test]
    fn only_the_eight_form_driven_nodes_take_a_draft() {
        assert!(is_draft_node("store_profile"));
        assert!(is_draft_node("origins"));
        assert!(!is_draft_node("menu"));
        assert!(!is_draft_node("settings"));
    }
}
