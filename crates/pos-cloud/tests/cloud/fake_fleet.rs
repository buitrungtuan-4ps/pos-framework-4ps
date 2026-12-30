// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory fleet read model and background-task health (ADR-0068).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::fleet::{FleetRow, FleetSort, FleetStore, FleetStoreError};
use pos_cloud::health::{TaskHealth, TaskHealthError, TaskHealthStore};
use pos_cloud::paging::{Page, PageRequest};
use pos_cloud::{Cloud, http};
use pos_cloud_api::paged::ListFilter;
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use store_postgres::FleetOrder;

use crate::fake_registry::window;
use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, NOW_MS, app_all, clock,
};

/// The fleet read model as an in-memory list of `(tenant, row)` — the binary joins four real tables,
/// but the handler and its online/offline derivation are the same code here.
#[derive(Clone, Default)]
pub(crate) struct FakeFleet {
    rows: Arc<Mutex<Vec<(TenantId, FleetRow)>>>,
}

impl FakeFleet {
    /// Seeds one store's fleet row under a tenant.
    pub(crate) fn with_row(self, tenant: TenantId, row: FleetRow) -> Self {
        self.rows.lock().expect("lock").push((tenant, row));
        self
    }
}

impl FleetStore for FakeFleet {
    async fn list_fleet(&self, tenant: TenantId) -> Result<Vec<FleetRow>, FleetStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|(row_tenant, _)| *row_tenant == tenant)
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn list_fleet_page(
        &self,
        tenant: TenantId,
        page: PageRequest,
        filter: &ListFilter<FleetSort>,
    ) -> Result<Page<FleetRow>, FleetStoreError> {
        let mut rows = self.list_fleet(tenant).await?;
        let needle = filter.search.clone().unwrap_or_default().to_lowercase();
        rows.retain(|row| row.name.to_lowercase().contains(&needle));
        if filter.sort == FleetSort(FleetOrder::Backlog) {
            rows.sort_by_key(|row| row.relay_backlog);
        }
        if filter.descending {
            rows.reverse();
        }
        Ok(window(rows, page))
    }

    async fn store_detail(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<FleetRow>, FleetStoreError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .find(|(row_tenant, row)| *row_tenant == tenant && row.store_id == store)
            .map(|(_, row)| row.clone()))
    }
}

/// A timestamp `offset_ms` before the fixed test clock's instant.
pub(crate) fn seen_ago(offset_ms: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(NOW_MS - offset_ms).expect("a valid instant")
}

/// The main router (for `/admin/login`) merged with the fleet sub-router, one shared admin store.
pub(crate) fn fleet_app(admin: FakeAdmin, fleet: FakeFleet) -> axum::Router {
    fleet_app_with_config(admin, fleet, FakeConfigTrees::default())
}

/// The same, with a config-tree store a test can publish a `locale` node into — the country the
/// single-store read compares a region against
/// ([ADR-0114](../../../docs/adr/0114-region-is-required-recorded-visible.md)).
pub(crate) fn fleet_app_with_config(
    admin: FakeAdmin,
    fleet: FakeFleet,
    config_trees: FakeConfigTrees,
) -> axum::Router {
    fleet_app_with_audit(admin, fleet, config_trees, Arc::new(NoopAuditRecorder))
}

/// The same again, with a real audit recorder — for the acknowledge route, whose whole point is the
/// entry it writes ([ADR-0114](../../../docs/adr/0114-region-is-required-recorded-visible.md)).
///
/// The acknowledgement store is the same `FakeConfigTrees` handle the tree comes from, mirroring
/// production, where both are the one `PostgresConfigTrees` over one pool.
pub(crate) fn fleet_app_with_audit(
    admin: FakeAdmin,
    fleet: FakeFleet,
    config_trees: FakeConfigTrees,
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
    http::router(app).merge(http::fleet_router(
        fleet,
        admin,
        clock(),
        config_trees.clone(),
        config_trees,
        audit,
    ))
}

/// The task-health store as an in-memory map of `task -> (last_tick_ms, detail)` — the binary upserts
/// a real table, but the handler and its staleness derivation are the same code here.
#[derive(Clone, Default)]
pub(crate) struct FakeTaskHealth {
    rows: Arc<Mutex<HashMap<String, (i64, serde_json::Value)>>>,
}

impl FakeTaskHealth {
    /// Seeds a loop's most recent tick.
    pub(crate) fn with_tick(self, task: &str, at_ms: i64, detail: serde_json::Value) -> Self {
        self.rows
            .lock()
            .expect("lock")
            .insert(task.to_owned(), (at_ms, detail));
        self
    }
}

impl TaskHealthStore for FakeTaskHealth {
    async fn record_tick(
        &self,
        task: &str,
        at: Timestamp,
        detail: &serde_json::Value,
    ) -> Result<(), TaskHealthError> {
        self.rows.lock().expect("lock").insert(
            task.to_owned(),
            (at.as_milliseconds_since_epoch(), detail.clone()),
        );
        Ok(())
    }

    async fn list_health(&self) -> Result<Vec<TaskHealth>, TaskHealthError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .map(|(task, (ms, detail))| TaskHealth {
                task: task.clone(),
                last_tick_at: Timestamp::from_milliseconds_since_epoch(*ms).expect("valid"),
                detail: detail.clone(),
            })
            .collect())
    }
}
