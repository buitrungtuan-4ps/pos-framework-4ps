// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The settings routes' shared fakes and the generic preview's `settings` node over them
//! ([ADR-0323](../../../../docs/adr/0323-settings-are-authored-then-published.md) decision 2).

use std::sync::Arc;

use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::http;
use pos_cloud::registry::{BrandRecord, EntityStatus, StoreRecord};
use pos_cloud::version::{Version, Versioned};

use crate::{
    FakeAdmin, FakeConfigTrees, FakeRegistry, FakeSettings, FakeStoreGroups, clock, settings_brand,
    settings_stores, tenant,
};

/// The generic preview's `settings` compile over no saved values and no store groups, for a test
/// whose point is another node (ADR-0323 decision 2).
pub(crate) fn settings_compile_over(
    registry: FakeRegistry,
    config_trees: FakeConfigTrees,
    admin: FakeAdmin,
) -> Arc<dyn http::SettingsCompile> {
    http::settings_compile(
        &pos_cloud::countries::registry(),
        pos_cloud_config::package_pin::WithPackages::new(
            FakeSettings::default(),
            pos_cloud_config::packages::InMemoryPackages::new(),
            pos_cloud_config::package_pin::InMemoryReleases::new(),
        ),
        registry,
        FakeStoreGroups::default(),
        config_trees,
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    )
}

/// The registry the settings routes' tests share: one brand over the first two stores, and a
/// third store of no brand.
pub(crate) fn settings_registry() -> FakeRegistry {
    let registry = FakeRegistry::default();
    let [first, second, third] = settings_stores();
    registry.brands.lock().expect("lock").push(Versioned::new(
        BrandRecord {
            brand_id: settings_brand(),
            tenant_id: tenant(),
            name: "Brand".to_owned(),
            status: EntityStatus::Active,
        },
        Version::new("1"),
    ));
    for (store_id, brand_id) in [
        (first, Some(settings_brand())),
        (second, Some(settings_brand())),
        (third, None),
    ] {
        registry.stores.lock().expect("lock").push(Versioned::new(
            StoreRecord {
                store_id,
                tenant_id: tenant(),
                brand_id,
                name: format!("Store {}", store_id.as_ulid()),
                status: EntityStatus::Active,
            },
            Version::new("1"),
        ));
    }
    registry
}

/// The generic preview with only its `settings` node, over the settings routes' very own values
/// (ADR-0323 decision 2).
pub(crate) fn settings_preview_app<St>(
    settings: St,
    (registry, groups): (FakeRegistry, FakeStoreGroups),
    config_trees: FakeConfigTrees,
    admin: FakeAdmin,
) -> axum::Router
where
    St: pos_cloud::settings::SettingsStore
        + pos_cloud_config::package_pin::SettingsPackages
        + Send
        + Sync
        + 'static,
{
    let compile = http::settings_compile(
        &pos_cloud::countries::registry(),
        settings,
        registry,
        groups,
        config_trees.clone(),
        admin.clone(),
        clock(),
        Arc::new(NoopAuditRecorder),
    );
    http::config_preview_router(
        config_trees,
        Vec::new(),
        compile,
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
    )
}
