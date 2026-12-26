// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a draft is kept in and compiled by: the draft store, and one compile per node a draft is
//! kept for, shared by the node routes, the draft routes and the preview
//! ([ADR-0331](../../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).

use std::sync::Arc;

use axum::response::Response;
use pos_cloud_config::config_drafts::ConfigDrafts;
use pos_proto::ids::{StoreId, TenantId};

use crate::http::store_groups::{BatchNode, BoxFuture, draft_batch_nodes};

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
    /// The drafts kept in `store`, compiled for capabilities, channels, tender, QR and vendor
    /// policies through their batch compiles.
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
