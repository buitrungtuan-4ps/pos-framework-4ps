// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The registry router over in-memory stores with the new-store values a created store is given
//! (ADR-0266 decision 1), kept apart so `cloud.rs` stays inside its size baseline.

use std::sync::{Arc, Mutex};

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::starting_roles::RoleSeeder;
use pos_cloud::{Cloud, http};
use pos_cloud_people::routes::StorePeople;
use pos_fakes::FakeStore;
use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{StoreId, TenantId};

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakePeople, FakeRegistry, FakeRollups, FakeSettings,
    FakeStoreGroups, FakeWebhooks, app_all, clock, provisioned_admin,
};

/// The stores a registry write settled the people of (ADR-0362, amendment 1). What settling publishes is
/// tested over PostgreSQL, whose registry knows which stores are archived.
#[derive(Clone, Default)]
pub(crate) struct SettledStores(pub(crate) Arc<Mutex<Vec<StoreId>>>);

impl StorePeople for SettledStores {
    fn settle(&self, _tenant: TenantId, store: StoreId) -> BoxFuture<'_, bool> {
        self.0.lock().expect("lock").push(store);
        Box::pin(async { true })
    }
}

/// The new-store values over in-memory settings, `registry` and `config_trees` (ADR-0266
/// decision 1).
pub(crate) fn starting_settings_over(
    registry: &FakeRegistry,
    config_trees: &FakeConfigTrees,
) -> Arc<dyn pos_cloud::starting_settings::StartingSettings> {
    http::starting_settings(
        &pos_cloud::countries::registry(),
        pos_cloud_config::package_pin::WithPackages::new(
            FakeSettings::default(),
            pos_cloud_config::packages::InMemoryPackages::new(),
            pos_cloud_config::package_pin::InMemoryReleases::new(),
        ),
        registry.clone(),
        FakeStoreGroups::default(),
        config_trees.clone(),
        provisioned_admin(),
        clock(),
        Arc::new(NoopAuditRecorder),
    )
}

/// As [`registry_app_over_people`], with the config trees the test reads and the new-store values a
/// created store is given (ADR-0266 decision 1).
pub(crate) fn registry_app_over(
    admin: FakeAdmin,
    registry: FakeRegistry,
    people: FakePeople,
    config_trees: FakeConfigTrees,
    audit: Arc<dyn AuditRecorder>,
    starting_settings: Arc<dyn pos_cloud::starting_settings::StartingSettings>,
) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees,
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::registry_router(
        registry,
        admin,
        clock(),
        audit,
        Arc::new(RoleSeeder::new(people)),
        starting_settings,
        (
            Arc::new(pos_cloud_config::config_drafts::InMemoryConfigDrafts::new()),
            Arc::new(SettledStores::default()),
        ),
    ))
}
