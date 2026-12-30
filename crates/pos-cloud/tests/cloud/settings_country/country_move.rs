// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A locale publish that moves a store to another country republishes its settings in the same
//! request, so it runs its new country's values and no longer its old one's
//! ([ADR-0318](../../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 4).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::registry::{EntityStatus, StoreRecord};
use pos_cloud::version::{Version, Versioned};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, FakeKeys, FakeRegistry, FakeRollups, FakeSettings, FakeStoreGroups,
    FakeWebhooks, admin_cookie, app_all, clock, provisioned_admin, put_with_cookie, tenant,
    tenant_layer_node, translations,
};

fn moving_store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x3180_5701))
}

/// The settings routes and the locale publish over one set of fakes, the locale publish holding
/// the republish seam as the binary wires it.
fn app(config_trees: &FakeConfigTrees) -> axum::Router {
    let admin = provisioned_admin();
    let registry = FakeRegistry::default();
    registry.stores.lock().expect("lock").push(Versioned::new(
        StoreRecord {
            store_id: moving_store(),
            tenant_id: tenant(),
            brand_id: None,
            name: "Moving".to_owned(),
            status: EntityStatus::Active,
        },
        Version::new("1"),
    ));
    let (settings, groups) = (FakeSettings::default(), FakeStoreGroups::default());
    let packages = pos_cloud_config::package_pin::WithPackages::new(
        settings,
        pos_cloud_config::packages::InMemoryPackages::new(),
        pos_cloud_config::package_pin::InMemoryReleases::new(),
    );
    let republish = http::settings_republish(
        &pos_cloud::countries::registry(),
        packages.clone(),
        registry.clone(),
        groups.clone(),
        config_trees.clone(),
        admin.clone(),
        clock(),
        Arc::new(NoopAuditRecorder),
    );
    let cloud = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    http::router(cloud)
        .merge(http::settings_router(
            translations::settings_rules(),
            packages,
            registry,
            groups,
            config_trees.clone(),
            admin.clone(),
            clock(),
            Arc::new(NoopAuditRecorder),
        ))
        .merge(http::config_locale_router(
            &pos_cloud::countries::registry(),
            (config_trees.clone(), Some(republish)),
            http::DraftNodes::new(Arc::new(
                pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
            )),
            admin,
            clock(),
            Arc::new(NoopAuditRecorder),
        ))
}

async fn publish_locale(router: &axum::Router, cookie: &str, country: &str) {
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": moving_store().to_string(),
        "country_code": country,
        "currency_code": "USD",
        "timezone": "UTC",
        "cutoff_hour": 4,
    });
    let published = router
        .clone()
        .oneshot(put_with_cookie("/admin/config/locale", &body, cookie))
        .await
        .expect("route the locale publish");
    assert_eq!(published.status(), StatusCode::OK);
}

async fn no_shift_selling(config_trees: &FakeConfigTrees) -> Option<serde_json::Value> {
    tenant_layer_node(config_trees, moving_store(), "shift")
        .await
        .and_then(|shift| shift.get("no_shift_selling").cloned())
}

#[tokio::test]
async fn a_store_that_moves_country_runs_the_new_countrys_value_and_not_the_old_ones() {
    let config_trees = FakeConfigTrees::default();
    let router = app(&config_trees);
    let cookie = admin_cookie(&router).await;
    publish_locale(&router, &cookie, "JP").await;

    let vietnam = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "setting_key": "shift.no_shift_selling",
        "scope": "SETTING_SCOPE_COUNTRY",
        "scope_id": "VN",
        "value": "NO_SHIFT_SELLING_REFUSE",
    });
    let written = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &vietnam, &cookie))
        .await
        .expect("route the write");
    assert_eq!(written.status(), StatusCode::OK);
    assert_eq!(
        no_shift_selling(&config_trees).await,
        None,
        "a store in Japan"
    );

    publish_locale(&router, &cookie, "VN").await;
    assert_eq!(
        no_shift_selling(&config_trees).await,
        Some(serde_json::json!("NO_SHIFT_SELLING_REFUSE")),
        "moved to Vietnam, with no settings write or publish of its own"
    );

    publish_locale(&router, &cookie, "JP").await;
    assert_eq!(
        no_shift_selling(&config_trees).await,
        None,
        "moved back, it no longer runs Vietnam's value"
    );
}
