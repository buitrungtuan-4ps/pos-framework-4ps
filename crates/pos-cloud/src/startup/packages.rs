// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The settings routes' store, and the package catch-up worker built over the same stores
//! ([ADR-0189](../../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md)).

use core::future::Future;
use std::sync::Arc;

use pos_cloud::audit::AuditRecorder;
use pos_cloud::clock::SystemClock;
use pos_cloud::{countries, http};
use pos_cloud_config::config_drafts::ConfigDrafts;
use pos_cloud_people::routes::{StorePeople, StorePeoplePublisher};
use store_postgres::PostgresStore;

/// The package catch-up hand-off and its worker, over the same stores the settings routes use: a
/// store that waited for an edge release is republished once it reports one (ADR-0189 decision 5).
pub(crate) fn package_catch_up(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> (
    http::PackageCatchUp,
    impl Future<Output = ()> + Send + 'static + use<>,
) {
    http::package_catch_up(
        &countries::registry(),
        settings_store(store),
        store.registry(),
        store.store_groups(),
        store.config_trees(),
        store.admin(),
        SystemClock,
        Arc::clone(audit),
    )
}

/// The settings routes' store: the settings, the packages they name and each store's release.
pub(super) fn settings_store(
    store: &PostgresStore,
) -> pos_cloud_config::package_pin::WithPackages<
    store_postgres::PostgresSettings,
    store_postgres::PostgresPackages,
    pos_cloud::fleet::FleetReleases<store_postgres::PostgresFleet>,
> {
    pos_cloud_config::package_pin::WithPackages::new(
        store.settings(),
        store.packages(),
        pos_cloud::fleet::FleetReleases(store.fleet()),
    )
}

/// What the generic preview compiles its `settings` node through: a store's saved settings as a
/// settings publish would write them, over the same stores the settings routes use (ADR-0323
/// decision 2).
pub(super) fn settings_compile(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> Arc<dyn http::SettingsCompile> {
    http::settings_compile(
        &countries::registry(),
        settings_store(store),
        store.registry(),
        store.store_groups(),
        store.config_trees(),
        store.admin(),
        SystemClock,
        Arc::clone(audit),
    )
}

/// What a store's archive and restore act on: its saved drafts, which are deleted with it (ADR-0331
/// decision 7), and its staff, taken out of its configuration until it is restored (ADR-0362, amendment 1).
pub(super) fn archived_store(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> (Arc<dyn ConfigDrafts>, Arc<dyn StorePeople>) {
    let people = StorePeoplePublisher {
        people: store.people(),
        config_trees: store.config_trees(),
        clock: SystemClock,
        audit: Arc::clone(audit),
    };
    (Arc::new(store.config_drafts()), Arc::new(people))
}

/// What a store created through the registry starts with (ADR-0266 decision 1), written and
/// published through the same stores the settings routes use.
pub(super) fn starting_settings(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> Arc<dyn pos_cloud::starting_settings::StartingSettings> {
    http::starting_settings(
        &countries::registry(),
        settings_store(store),
        store.registry(),
        store.store_groups(),
        store.config_trees(),
        store.admin(),
        SystemClock,
        Arc::clone(audit),
    )
}

/// The locale publish's stores: the configuration trees the `locale` node is written onto, and
/// what republishes a store's settings when its country changes (ADR-0318 decision 4), over the
/// same stores the settings routes use.
pub(super) fn locale_stores(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> (
    store_postgres::PostgresConfigTrees,
    Option<Arc<dyn pos_cloud::settings_republish::SettingsRepublish>>,
) {
    let republish = http::settings_republish(
        &countries::registry(),
        settings_store(store),
        store.registry(),
        store.store_groups(),
        store.config_trees(),
        store.admin(),
        SystemClock,
        Arc::clone(audit),
    );
    (store.config_trees(), Some(republish))
}
