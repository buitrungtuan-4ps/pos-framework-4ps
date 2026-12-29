// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory store groups and campaigns, and the applications their tests run on (ADR-0122).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::campaigns::{CampaignStore, CampaignStoreError};
use pos_cloud::config_tree::ConfigTreeState;
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::store_groups::{
    BatchResult, ConfigBatch, ConfigBatchId, StoreGroup, StoreGroupId, StoreGroupStore,
    StoreGroupStoreError,
};
use pos_cloud::version::{CreateOutcome, UpdateOutcome, Version, Versioned};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::campaign::PublishedCampaign;
use pos_proto::ids::{CampaignId, StoreId, TenantId};
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeCatalog, FakeConfigTrees, FakeFloor, FakeInventory, FakeKeys, FakePeople,
    FakeReasonCodes, FakeRegistry, FakeRollups, FakeTaxRates, FakeWebhooks, app_all, clock,
    json_body, post_with_cookie, settings_compile_over,
};

/// An in-memory `StoreGroupStore` for the batch-publish route tests.
///
/// Version-carrying like the real thing, because the membership write is conditional (ADR-0094),
/// and it keeps the batch tables as flat lists — which is enough to prove the property the record
/// actually promises: **every member gets a row**, whatever happened at it.
/// One stored group: the tenant that owns it, and the record with the version it stands at.
pub(crate) type StoreGroupRow = (TenantId, Versioned<StoreGroup>);

/// A cohort's membership, keyed as `store_group_members` is.
pub(crate) type StoreGroupMembers = HashMap<(TenantId, StoreGroupId), Vec<StoreId>>;

/// One recorded per-store outcome, keyed as `config_batch_results` is.
pub(crate) type BatchResultRow = (TenantId, ConfigBatchId, BatchResult);

#[derive(Clone, Default)]
pub(crate) struct FakeStoreGroups {
    groups: Arc<Mutex<Vec<StoreGroupRow>>>,
    pub(crate) members: Arc<Mutex<StoreGroupMembers>>,
    pub(crate) batches: Arc<Mutex<Vec<ConfigBatch>>>,
    pub(crate) results: Arc<Mutex<Vec<BatchResultRow>>>,
    next_version: Arc<Mutex<u64>>,
}

impl FakeStoreGroups {
    /// The fake's stand-in for `xmin` (ADR-0094).
    fn mint(&self) -> Version {
        let mut next = self.next_version.lock().expect("lock");
        *next += 1;
        Version::new(next.to_string())
    }

    /// Seeds a group and its membership without going through the routes.
    pub(crate) fn seed(&self, group: StoreGroup, members: &[StoreId]) {
        let version = self.mint();
        let key = (group.tenant_id, group.group_id);
        self.groups
            .lock()
            .expect("lock")
            .push((group.tenant_id, Versioned::new(group, version)));
        self.members
            .lock()
            .expect("lock")
            .insert(key, members.to_vec());
    }
}

impl StoreGroupStore for FakeStoreGroups {
    async fn create_group(&self, group: &StoreGroup) -> Result<Version, StoreGroupStoreError> {
        let version = self.mint();
        self.groups.lock().expect("lock").push((
            group.tenant_id,
            Versioned::new(group.clone(), version.clone()),
        ));
        Ok(version)
    }

    async fn list_groups(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<StoreGroup>>, StoreGroupStoreError> {
        Ok(self
            .groups
            .lock()
            .expect("lock")
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn update_group(
        &self,
        group: &StoreGroup,
        expected: &Version,
    ) -> Result<UpdateOutcome, StoreGroupStoreError> {
        let version = self.mint();
        let mut rows = self.groups.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|(owner, row)| {
            *owner == group.tenant_id && row.record.group_id == group.group_id
        }) else {
            return Ok(UpdateOutcome::NotFound);
        };
        if row.1.etag != *expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.1 = Versioned::new(group.clone(), version.clone());
        Ok(UpdateOutcome::Updated(version))
    }

    async fn list_members(
        &self,
        tenant_id: TenantId,
        group_id: StoreGroupId,
    ) -> Result<Vec<StoreId>, StoreGroupStoreError> {
        Ok(self
            .members
            .lock()
            .expect("lock")
            .get(&(tenant_id, group_id))
            .cloned()
            .unwrap_or_default())
    }

    async fn set_members(
        &self,
        tenant_id: TenantId,
        group_id: StoreGroupId,
        members: &[StoreId],
        expected: &Version,
    ) -> Result<UpdateOutcome, StoreGroupStoreError> {
        let version = self.mint();
        let mut rows = self.groups.lock().expect("lock");
        let Some(row) = rows
            .iter_mut()
            .find(|(owner, row)| *owner == tenant_id && row.record.group_id == group_id)
        else {
            return Ok(UpdateOutcome::NotFound);
        };
        if row.1.etag != *expected {
            return Ok(UpdateOutcome::VersionMismatch);
        }
        row.1 = Versioned::new(row.1.record.clone(), version.clone());
        self.members
            .lock()
            .expect("lock")
            .insert((tenant_id, group_id), members.to_vec());
        Ok(UpdateOutcome::Updated(version))
    }

    async fn start_batch(&self, batch: &ConfigBatch) -> Result<(), StoreGroupStoreError> {
        self.batches.lock().expect("lock").push(batch.clone());
        Ok(())
    }

    async fn record_result(
        &self,
        tenant_id: TenantId,
        batch_id: ConfigBatchId,
        result: &BatchResult,
    ) -> Result<(), StoreGroupStoreError> {
        self.results
            .lock()
            .expect("lock")
            .push((tenant_id, batch_id, result.clone()));
        Ok(())
    }

    async fn finish_batch(
        &self,
        tenant_id: TenantId,
        batch_id: ConfigBatchId,
        finished_at_ms: i64,
    ) -> Result<(), StoreGroupStoreError> {
        if let Some(batch) = self
            .batches
            .lock()
            .expect("lock")
            .iter_mut()
            .find(|batch| batch.tenant_id == tenant_id && batch.batch_id == batch_id)
        {
            batch.finished_at_ms = Some(finished_at_ms);
        }
        Ok(())
    }

    async fn list_batches(
        &self,
        tenant_id: TenantId,
        group_id: StoreGroupId,
        limit: u32,
    ) -> Result<Vec<ConfigBatch>, StoreGroupStoreError> {
        let batches = self.batches.lock().expect("lock");
        let mut mine: Vec<ConfigBatch> = batches
            .iter()
            .filter(|batch| batch.tenant_id == tenant_id && batch.group_id == group_id)
            .cloned()
            .collect();
        mine.sort_by(|left, right| right.started_at_ms.cmp(&left.started_at_ms));
        mine.truncate(limit as usize);
        Ok(mine)
    }

    async fn batch_results(
        &self,
        tenant_id: TenantId,
        batch_id: ConfigBatchId,
    ) -> Result<Vec<BatchResult>, StoreGroupStoreError> {
        Ok(self
            .results
            .lock()
            .expect("lock")
            .iter()
            .filter(|(owner, batch, _)| *owner == tenant_id && *batch == batch_id)
            .map(|(_, _, result)| result.clone())
            .collect())
    }
}

/// A `CampaignStore` that holds nothing — the batch registry needs all seven authoring seams, and
/// these tests exercise the `menu` and `tax` nodes.
#[derive(Clone, Default)]
pub(crate) struct FakeCampaigns;

impl CampaignStore for FakeCampaigns {
    async fn list_campaigns(
        &self,
        _tenant_id: TenantId,
    ) -> Result<Vec<Versioned<PublishedCampaign>>, CampaignStoreError> {
        Ok(Vec::new())
    }

    async fn get_campaign(
        &self,
        _tenant_id: TenantId,
        _campaign_id: CampaignId,
    ) -> Result<Option<Versioned<PublishedCampaign>>, CampaignStoreError> {
        Ok(None)
    }

    async fn create_campaign(
        &self,
        _tenant_id: TenantId,
        _campaign: &PublishedCampaign,
    ) -> Result<CreateOutcome, CampaignStoreError> {
        Ok(CreateOutcome::Created(Version::new("1")))
    }

    async fn update_campaign(
        &self,
        _tenant_id: TenantId,
        _campaign: &PublishedCampaign,
        _expected: &Version,
    ) -> Result<UpdateOutcome, CampaignStoreError> {
        Ok(UpdateOutcome::NotFound)
    }

    async fn delete_campaign(
        &self,
        _tenant_id: TenantId,
        _campaign_id: CampaignId,
    ) -> Result<(), CampaignStoreError> {
        Ok(())
    }
}

/// The console surface a batch test needs: the catalog to author a menu with, the group routes,
/// and the batch registry over the same seams `main.rs` builds it from.
///
/// The generic preview (F11) is merged here rather than in a helper of its own, and for the reason
/// it exists: it compiles through the *same* node table the batch does, so a test that publishes
/// through the batch and then previews the same node is asking the one question worth asking — do
/// the two agree?
pub(crate) fn store_group_app(
    admin: FakeAdmin,
    groups: FakeStoreGroups,
    registry: FakeRegistry,
    config_trees: FakeConfigTrees,
    catalog: FakeCatalog,
) -> axum::Router {
    store_group_app_with_fees(
        admin,
        groups,
        registry,
        config_trees,
        catalog,
        InMemoryFeeRules::new(),
        Arc::new(NoopAuditRecorder),
    )
}

/// [`store_group_app`] over a tenant's fee rules, which a menu batch brings to each member, with
/// the group routes recording to `audit`.
pub(crate) fn store_group_app_with_fees(
    admin: FakeAdmin,
    groups: FakeStoreGroups,
    registry: FakeRegistry,
    config_trees: FakeConfigTrees,
    catalog: FakeCatalog,
    fee_rules: InMemoryFeeRules,
    audit: Arc<dyn AuditRecorder>,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    let people = FakePeople::over(&groups);
    http::router(app)
        .merge(http::catalog_router(
            catalog.clone(),
            admin.clone(),
            clock(),
            Arc::new(NoopAuditRecorder),
        ))
        .merge(http::store_group_router(
            groups,
            registry.clone(),
            config_trees.clone(),
            http::batch_nodes(
                (
                    catalog.clone(),
                    pos_cloud_config::package_pin::InMemoryReleases::new(),
                ),
                FakeTaxRates::default(),
                FakeCampaigns,
                FakeInventory::default(),
                FakeReasonCodes::default(),
                (people.clone(), config_trees.clone()),
                FakeFloor::default(),
                fee_rules.clone(),
                registry.clone(),
            ),
            people,
            admin.clone(),
            clock(),
            audit,
        ))
        .merge(http::config_preview_router(
            config_trees.clone(),
            http::batch_nodes(
                (
                    catalog,
                    pos_cloud_config::package_pin::InMemoryReleases::new(),
                ),
                FakeTaxRates::default(),
                FakeCampaigns,
                FakeInventory::default(),
                FakeReasonCodes::default(),
                (FakePeople::default(), config_trees.clone()),
                FakeFloor::default(),
                fee_rules,
                registry.clone(),
            ),
            settings_compile_over(registry, config_trees, admin.clone()),
            http::DraftNodes::new(Arc::new(
                pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
            )),
            admin,
            clock(),
        ))
}

/// Gives one store the `tax` and `locale` nodes a `menu` batch requires (ADR-0122 §7), by writing
/// the Store layer directly — the point under test is the batch, not how the prerequisites got
/// there.
pub(crate) fn seed_menu_prerequisites(
    config_trees: &FakeConfigTrees,
    tenant_id: TenantId,
    store_id: StoreId,
) {
    config_trees.rows.lock().expect("lock").insert(
        (tenant_id, store_id),
        Versioned::new(
            ConfigTreeState {
                layers: [
                    serde_json::json!({}),
                    serde_json::json!({}),
                    serde_json::json!({ "tax": { "rates": [] }, "locale": { "currency_code": "VND" } }),
                    serde_json::json!({}),
                ],
                history: Vec::new(),
                k: 8,
            },
            Version::new("seed"),
        ),
    );
}

/// Authors one menu through the catalog routes and returns its id.
pub(crate) async fn author_a_menu(router: &axum::Router, cookie: &str, tenant: &str) -> String {
    let menu = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/menus",
            &serde_json::json!({ "tenant_id": tenant, "name": "Standard" }),
            cookie,
        ))
        .await
        .expect("route create menu");
    assert_eq!(menu.status(), StatusCode::CREATED);
    json_body(menu).await["menu_id"]
        .as_str()
        .expect("a menu id")
        .to_owned()
}
