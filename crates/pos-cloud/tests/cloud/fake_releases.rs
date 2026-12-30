// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory configuration releases and scheduled publishes, and the application their tests run on.

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeCampaigns, FakeCatalog, FakeConfigTrees, FakeFloor, FakeInventory, FakeKeys,
    FakePeople, FakeReasonCodes, FakeRegistry, FakeRollups, FakeStoreGroups, FakeTaxRates,
    FakeWebhooks, app_all, clock, json_body, post_with_cookie,
};

// Config releases (ADR-0125): one decision, many writes
// ---------------------------------------------------------------------------------------------

/// The release identity and roll-up, in memory.
#[derive(Clone, Default)]
pub(crate) struct FakeReleases {
    rows: Arc<Mutex<Vec<pos_cloud::releases::Release>>>,
}

impl pos_cloud::releases::ReleaseStore for FakeReleases {
    async fn create(
        &self,
        release: &pos_cloud::releases::NewRelease,
    ) -> Result<(), pos_cloud::releases::ReleaseStoreError> {
        self.rows
            .lock()
            .expect("lock")
            .push(pos_cloud::releases::Release {
                id: release.id.clone(),
                tenant_id: release.tenant_id,
                name: release.name.clone(),
                status: pos_cloud::releases::ReleaseStatus::Draft,
                target_group_id: release.target_group_id.clone(),
                moment: release.moment.clone(),
                created_by: release.created_by.clone(),
                created_at_ms: 0,
                updated_at_ms: 0,
            });
        Ok(())
    }

    async fn list_for_tenant(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<pos_cloud::releases::Release>, pos_cloud::releases::ReleaseStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| row.tenant_id == tenant_id)
            .cloned()
            .collect())
    }

    async fn fetch_one(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> Result<Option<pos_cloud::releases::Release>, pos_cloud::releases::ReleaseStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|row| row.tenant_id == tenant_id && row.id == id)
            .cloned())
    }

    async fn set_status(
        &self,
        tenant_id: TenantId,
        id: &str,
        status: pos_cloud::releases::ReleaseStatus,
    ) -> Result<bool, pos_cloud::releases::ReleaseStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows
            .iter_mut()
            .find(|row| row.tenant_id == tenant_id && row.id == id)
        else {
            return Ok(false);
        };
        row.status = status;
        Ok(true)
    }

    async fn in_flight(
        &self,
    ) -> Result<Vec<pos_cloud::releases::Release>, pos_cloud::releases::ReleaseStoreError> {
        Ok(Vec::new())
    }
}

/// The pair rows, in memory.
#[derive(Clone, Default)]
pub(crate) struct FakeScheduledPublishes {
    pub(crate) rows: Arc<Mutex<Vec<pos_cloud::scheduling::ScheduledPublish>>>,
}

impl pos_cloud::scheduling::ScheduledPublishStore for FakeScheduledPublishes {
    async fn schedule(
        &self,
        publish: &pos_cloud::scheduling::NewScheduledPublish,
    ) -> Result<(), pos_cloud::scheduling::ScheduledPublishError> {
        self.rows
            .lock()
            .expect("lock")
            .push(pos_cloud::scheduling::ScheduledPublish {
                id: publish.id.clone(),
                tenant_id: publish.tenant_id,
                store_id: publish.store_id,
                node_key: publish.node_key.clone(),
                node_value: publish.node_value.clone(),
                effective_at_ms: publish.effective_at_ms,
                status: pos_cloud::scheduling::ScheduledPublishStatus::Pending,
                created_at_ms: 0,
                applied_version_id: None,
                release_id: publish.release_id.clone(),
                failure: None,
                resolved_timezone: publish.resolved_timezone.clone(),
            });
        Ok(())
    }

    async fn came_due(
        &self,
        _since_ms: i64,
        _now_ms: i64,
    ) -> Result<bool, pos_cloud::scheduling::ScheduledPublishError> {
        Ok(false)
    }

    async fn due_stores(
        &self,
        _now_ms: i64,
    ) -> Result<Vec<(TenantId, StoreId)>, pos_cloud::scheduling::ScheduledPublishError> {
        Ok(Vec::new())
    }

    async fn due(
        &self,
        _tenant_id: TenantId,
        _store_id: StoreId,
        _now_ms: i64,
    ) -> Result<
        Vec<pos_cloud::scheduling::ScheduledPublish>,
        pos_cloud::scheduling::ScheduledPublishError,
    > {
        Ok(Vec::new())
    }

    async fn list_for_store(
        &self,
        _tenant_id: TenantId,
        _store_id: StoreId,
    ) -> Result<
        Vec<pos_cloud::scheduling::ScheduledPublish>,
        pos_cloud::scheduling::ScheduledPublishError,
    > {
        Ok(Vec::new())
    }

    async fn cancel(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> Result<bool, pos_cloud::scheduling::ScheduledPublishError> {
        let mut rows = self.rows.lock().expect("lock");
        let Some(row) = rows.iter_mut().find(|row| {
            row.tenant_id == tenant_id
                && row.id == id
                && row.status == pos_cloud::scheduling::ScheduledPublishStatus::Pending
        }) else {
            return Ok(false);
        };
        row.status = pos_cloud::scheduling::ScheduledPublishStatus::Cancelled;
        Ok(true)
    }

    async fn mark_applied(
        &self,
        _id: &str,
        _version_id: &str,
    ) -> Result<(), pos_cloud::scheduling::ScheduledPublishError> {
        Ok(())
    }

    async fn mark_failed(
        &self,
        _id: &str,
        _failure: &str,
    ) -> Result<(), pos_cloud::scheduling::ScheduledPublishError> {
        Ok(())
    }

    async fn list_for_release(
        &self,
        tenant_id: TenantId,
        release_id: &str,
    ) -> Result<Vec<pos_cloud::scheduling::ReleasePair>, pos_cloud::scheduling::ScheduledPublishError>
    {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|row| {
                row.tenant_id == tenant_id && row.release_id.as_deref() == Some(release_id)
            })
            .map(pos_cloud::scheduling::ReleasePair::from)
            .collect())
    }
}

/// The console surface a release test needs, over the same node table `main.rs` builds.
pub(crate) fn config_release_app(
    admin: FakeAdmin,
    releases: FakeReleases,
    scheduled: FakeScheduledPublishes,
    groups: FakeStoreGroups,
    registry: FakeRegistry,
    config_trees: FakeConfigTrees,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::config_release_router(
        releases,
        scheduled,
        groups,
        registry.clone(),
        config_trees.clone(),
        http::batch_nodes(
            (
                FakeCatalog::default(),
                pos_cloud_config::package_pin::InMemoryReleases::new(),
            ),
            FakeTaxRates::default(),
            FakeCampaigns,
            FakeInventory::default(),
            FakeReasonCodes::default(),
            (FakePeople::default(), config_trees),
            FakeFloor::default(),
            InMemoryFeeRules::new(),
            registry,
        ),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// Creates a draft aimed at `group_id` with a Monday-04:00 wall-clock moment, and returns its id.
pub(crate) async fn draft_a_release(
    router: &axum::Router,
    cookie: &str,
    tenant: &str,
    group: &str,
) -> String {
    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/config-releases",
            &serde_json::json!({
                "tenant_id": tenant,
                "name": "Tết 2027",
                "target_group_id": group,
                "wall_clock_date": "2027-02-08",
                "wall_clock_time": "04:00",
            }),
            cookie,
        ))
        .await
        .expect("route the create");
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = json_body(created).await;
    assert_eq!(
        body["status"], "draft",
        "a new release is not yet scheduled"
    );
    body["release_id"].as_str().expect("release_id").to_owned()
}
