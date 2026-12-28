// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a draft is kept in and compiled by: the draft store, and one compile per node a draft is
//! kept for, shared by the node routes, the draft routes and the preview
//! ([ADR-0331](../../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).

use std::sync::Arc;

use axum::response::Response;
use pos_cloud_config::config_drafts::ConfigDrafts;
use pos_proto::ids::{StoreId, TenantId};

use pos_country::CountryRegistry;
use pos_proto::locale::CountryCode;

use crate::http::config_nodes::locale::{
    PackedFacts, PublishLocaleRequest, checked_locale_node, packed_facts, republish_if_moved,
};
use crate::http::config_nodes::store_profile::{PublishStoreProfileRequest, checked_profile};
use crate::http::store_groups::{BatchNode, BoxFuture, draft_batch_nodes};
use crate::settings_republish::SettingsRepublish;

/// One node's draft compile: what a draft's body becomes, by the code the node's own publish runs.
pub(in crate::http) trait DraftCompile: Send + Sync {
    /// The draft's node, one of `DRAFT_NODES`.
    fn node(&self) -> &'static str;

    /// The audit action the node's own publish records.
    fn audit_action(&self) -> &'static str;

    /// The `(key, value)` pairs the body compiles to at a store, or the publish's own refusal.
    fn compile<'a>(
        &'a self,
        tenant_id: TenantId,
        store_id: StoreId,
        body: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<Vec<(String, serde_json::Value)>, Response>>;

    /// What the node's own publish does once its version is saved, given the country the store ran
    /// before it. Nothing, but for `locale`, whose move to another country republishes the store's
    /// settings (ADR-0318 decision 4).
    fn after_publish<'a>(
        &'a self,
        _tenant_id: TenantId,
        _store_id: StoreId,
        _country_before: Option<CountryCode>,
        _published: &'a [(String, serde_json::Value)],
    ) -> BoxFuture<'a, ()> {
        Box::pin(core::future::ready(()))
    }
}

/// A draft compiled through a node's batch compile, the code its `PUT`, a group batch and the
/// preview share.
struct BatchDraft {
    node: &'static str,
    batch: Arc<dyn BatchNode>,
}

impl DraftCompile for BatchDraft {
    fn node(&self) -> &'static str {
        self.node
    }

    fn audit_action(&self) -> &'static str {
        self.batch.audit_action()
    }

    fn compile<'a>(
        &'a self,
        tenant_id: TenantId,
        store_id: StoreId,
        body: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<Vec<(String, serde_json::Value)>, Response>> {
        Box::pin(async move {
            let plan = self.batch.plan(tenant_id, body).await?;
            plan.compile_for(store_id).await
        })
    }
}

/// The request body a draft holds, with the tenant and store put back, read as the route's own
/// request type.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the refusal the caller returns"
)]
fn route_request<T: serde::de::DeserializeOwned>(
    node: &str,
    (tenant_id, store_id): (TenantId, StoreId),
    body: &serde_json::Value,
) -> Result<T, Response> {
    let mut whole = body.clone();
    if let Some(fields) = whole.as_object_mut() {
        fields.insert("tenant_id".to_owned(), tenant_id.to_string().into());
        fields.insert("store_id".to_owned(), store_id.to_string().into());
    }
    serde_json::from_value(whole).map_err(|error| {
        pos_cloud_api::response::api_error(
            pos_proto::ErrorStatus::InvalidArgument,
            format!("the saved draft of {node} no longer reads as its request: {error}"),
        )
    })
}

/// A `locale` draft, compiled by the locale route's own check, which republishes the store's
/// settings when it moves the store to another country.
struct LocaleDraft {
    facts: Arc<PackedFacts>,
    republish: Option<Arc<dyn SettingsRepublish>>,
}

impl DraftCompile for LocaleDraft {
    fn node(&self) -> &'static str {
        "locale"
    }

    fn audit_action(&self) -> &'static str {
        "config.locale.publish"
    }

    fn compile<'a>(
        &'a self,
        tenant_id: TenantId,
        store_id: StoreId,
        body: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<Vec<(String, serde_json::Value)>, Response>> {
        Box::pin(async move {
            let request: PublishLocaleRequest =
                route_request("locale", (tenant_id, store_id), body)?;
            let value = checked_locale_node(&request, &self.facts)?;
            Ok(vec![("locale".to_owned(), value)])
        })
    }

    fn after_publish<'a>(
        &'a self,
        tenant_id: TenantId,
        store_id: StoreId,
        country_before: Option<CountryCode>,
        published: &'a [(String, serde_json::Value)],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let after = published
                .iter()
                .find(|(key, _)| key == "locale")
                .and_then(|(_, value)| value.get("country_code"))
                .and_then(serde_json::Value::as_str)
                .and_then(|code| CountryCode::parse(code).ok());
            republish_if_moved(
                self.republish.as_ref(),
                (tenant_id, store_id),
                country_before,
                after,
            )
            .await;
        })
    }
}

/// A `store_profile` draft, compiled by the store-profile route's own check.
struct StoreProfileDraft {
    countries: Arc<CountryRegistry>,
}

impl DraftCompile for StoreProfileDraft {
    fn node(&self) -> &'static str {
        "store_profile"
    }

    fn audit_action(&self) -> &'static str {
        "config.store_profile.publish"
    }

    fn compile<'a>(
        &'a self,
        tenant_id: TenantId,
        store_id: StoreId,
        body: &'a serde_json::Value,
    ) -> BoxFuture<'a, Result<Vec<(String, serde_json::Value)>, Response>> {
        Box::pin(async move {
            let request: PublishStoreProfileRequest =
                route_request("store_profile", (tenant_id, store_id), body)?;
            let profile = checked_profile(&self.countries, &request)?;
            let value = serde_json::to_value(profile)
                .map_err(|_| pos_cloud_api::response::service_unavailable("config-tree"))?;
            Ok(vec![("store_profile".to_owned(), value)])
        })
    }
}

/// The node a draft of a batch node is kept under: the registry names the `vendors` node's compile
/// `vendor_policies`, after what a batch request carries.
fn draft_node_of(batch_key: &'static str) -> &'static str {
    if batch_key == "vendor_policies" {
        "vendors"
    } else {
        batch_key
    }
}

/// The draft store and the compiles of the nodes a draft is kept for. Cheap to clone; every clone
/// shares the same store.
#[derive(Clone)]
pub struct DraftNodes {
    store: Arc<dyn ConfigDrafts>,
    compiles: Arc<Vec<Arc<dyn DraftCompile>>>,
}

impl std::fmt::Debug for DraftNodes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DraftNodes")
            .field(
                "nodes",
                &self.compiles.iter().map(|c| c.node()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl DraftNodes {
    /// The drafts kept in `store`, compiled for capabilities, channels, tender, QR, vendor
    /// policies and origins through their batch compiles.
    #[must_use]
    pub fn new(store: Arc<dyn ConfigDrafts>) -> Self {
        let compiles = draft_batch_nodes()
            .into_iter()
            .map(|batch| {
                Arc::new(BatchDraft {
                    node: draft_node_of(batch.key()),
                    batch,
                }) as Arc<dyn DraftCompile>
            })
            .collect();
        Self {
            store,
            compiles: Arc::new(compiles),
        }
    }

    /// The same drafts, also compiled for `locale` and `store_profile` by their routes' own checks
    /// against the compiled country packs.
    #[must_use]
    pub fn with_store_nodes(
        mut self,
        countries: Arc<CountryRegistry>,
        republish: Option<Arc<dyn SettingsRepublish>>,
    ) -> Self {
        let mut compiles: Vec<Arc<dyn DraftCompile>> = self.compiles.as_ref().clone();
        compiles.push(Arc::new(LocaleDraft {
            facts: Arc::new(packed_facts(&countries)),
            republish,
        }));
        compiles.push(Arc::new(StoreProfileDraft { countries }));
        self.compiles = Arc::new(compiles);
        self
    }

    /// Where the drafts are kept, shared.
    #[must_use]
    pub fn shared_store(&self) -> Arc<dyn ConfigDrafts> {
        Arc::clone(&self.store)
    }

    /// Where the drafts are kept.
    pub(in crate::http) fn store(&self) -> &dyn ConfigDrafts {
        self.store.as_ref()
    }

    /// The compile of `node`'s drafts, if a draft of it can be compiled here.
    pub(in crate::http) fn compile_of(&self, node: &str) -> Option<&dyn DraftCompile> {
        self.compiles
            .iter()
            .find(|compile| compile.node() == node)
            .map(AsRef::as_ref)
    }
}
