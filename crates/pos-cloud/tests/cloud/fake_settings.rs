// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory setting values, and the applications the settings tests run on (ADR-0160 decision 3).

use std::sync::{Arc, Mutex};

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::config_tree::{ConfigTreeState, ConfigTreeStore};
use pos_cloud::registry::EntityStatus;
use pos_cloud::store_groups::{StoreGroup, StoreGroupId};
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeOtaReports, FakeRollups, FakeStoreGroups,
    FakeWebhooks, app_all, clock, internal_secret, provisioned_admin, settings_preview_app,
    settings_registry, tenant, translations,
};

/// A tenant-scoped in-memory `SettingsStore`: a write replaces the value in its slot.
#[derive(Default, Clone)]
pub(crate) struct FakeSettings {
    rows: Arc<Mutex<Vec<(TenantId, pos_cloud::settings::SettingValue)>>>,
}

impl pos_cloud::settings::SettingsStore for FakeSettings {
    async fn list(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<pos_cloud::settings::SettingValue>, pos_cloud::settings::SettingsStoreError>
    {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, value)| value.clone())
            .collect())
    }

    async fn put(
        &self,
        tenant_id: TenantId,
        value: &pos_cloud::settings::SettingValue,
    ) -> Result<(), pos_cloud::settings::SettingsStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        rows.retain(|(owner, held)| {
            !(*owner == tenant_id
                && held.setting_key == value.setting_key
                && held.scope == value.scope
                && held.scope_id == value.scope_id)
        });
        rows.push((tenant_id, value.clone()));
        Ok(())
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        setting_key: &str,
        scope: pos_proto::settings::SettingScope,
        scope_id: &str,
    ) -> Result<bool, pos_cloud::settings::SettingsStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|(owner, held)| {
            !(*owner == tenant_id
                && held.setting_key == setting_key
                && held.scope.known() == scope
                && held.scope_id == scope_id)
        });
        Ok(rows.len() < before)
    }
}

pub(crate) const NO_SHIFT_SELLING: &str = "shift.no_shift_selling";

pub(crate) fn settings_brand() -> pos_cloud::registry::BrandId {
    pos_cloud::registry::BrandId::new(Ulid::from_u128(0xB4A0D))
}

/// Three stores of one tenant: two of a brand, one without; a group holding the first and the
/// third; and a second group, archived.
pub(crate) fn settings_stores() -> [StoreId; 3] {
    [
        StoreId::new(Ulid::from_u128(0x5A01)),
        StoreId::new(Ulid::from_u128(0x5A02)),
        StoreId::new(Ulid::from_u128(0x5A03)),
    ]
}

pub(crate) fn settings_group() -> StoreGroupId {
    StoreGroupId::new(Ulid::from_u128(0x6A01))
}

pub(crate) fn archived_group() -> StoreGroupId {
    StoreGroupId::new(Ulid::from_u128(0x6A02))
}

/// The settings routes over fakes, with the layout above seeded.
pub(crate) fn settings_app() -> (axum::Router, FakeConfigTrees, FakeStoreGroups) {
    settings_app_with(Arc::new(NoopAuditRecorder))
}

/// [`settings_app`], with the settings routes recording to `audit`.
pub(crate) fn settings_app_with(
    audit: Arc<dyn AuditRecorder>,
) -> (axum::Router, FakeConfigTrees, FakeStoreGroups) {
    let (router, config_trees, groups, _) = settings_app_with_packages(
        audit,
        pos_cloud_config::packages::InMemoryPackages::new(),
        pos_cloud_config::package_pin::InMemoryReleases::new(),
    );
    (router, config_trees, groups)
}

/// [`settings_app_with`], with the package versions the `package` settings may name (ADR-0189),
/// and the admin store, so a test can sign in a person of any role.
pub(crate) fn settings_app_with_packages(
    audit: Arc<dyn AuditRecorder>,
    packages: pos_cloud_config::packages::InMemoryPackages,
    releases: pos_cloud_config::package_pin::InMemoryReleases,
) -> (axum::Router, FakeConfigTrees, FakeStoreGroups, FakeAdmin) {
    let admin = provisioned_admin();
    let config_trees = FakeConfigTrees::default();
    let registry = settings_registry();
    let [first, second, third] = settings_stores();
    let groups = FakeStoreGroups::default();
    groups.seed(
        StoreGroup {
            group_id: settings_group(),
            tenant_id: tenant(),
            name: "North".to_owned(),
            status: EntityStatus::Active,
        },
        &[first, third],
    );
    groups.seed(
        StoreGroup {
            group_id: archived_group(),
            tenant_id: tenant(),
            name: "Closed".to_owned(),
            status: EntityStatus::Archived,
        },
        &[second],
    );
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config_trees.clone(),
        FakeWebhooks::default(),
    );
    let settings = pos_cloud_config::package_pin::WithPackages::new(
        FakeSettings::default(),
        packages,
        releases,
    );
    // A rollback writes back the setting values it restored, as the binary wires it (ADR-0246).
    let held = (registry.clone(), groups.clone(), config_trees.clone());
    let rollback = http::rollback_settings(settings.clone(), held.0, held.1, held.2);
    let app = app.with_rollback_settings(rollback);
    // The package catch-up over the very same fakes, handed to the OTA report route below
    // (ADR-0189 decision 5); its worker runs on the test's runtime.
    let (catch_up, worker) = http::package_catch_up(
        &pos_cloud::countries::registry(),
        settings.clone(),
        registry.clone(),
        groups.clone(),
        config_trees.clone(),
        admin.clone(),
        clock(),
        Arc::clone(&audit),
    );
    tokio::spawn(worker);
    let preview = settings_preview_app(
        settings.clone(),
        (registry.clone(), groups.clone()),
        config_trees.clone(),
        admin.clone(),
    );
    let router = http::router(app)
        .merge(http::settings_router(
            translations::settings_rules(),
            settings,
            registry,
            groups.clone(),
            config_trees.clone(),
            admin.clone(),
            clock(),
            audit,
        ))
        .merge(preview)
        .merge(http::ota_report_router(
            FakeOtaReports::default(),
            clock(),
            FakeKeys::default(),
            Some(internal_secret()),
            Some(catch_up),
        ))
        // The tender publish, whose node the tip keys share (ADR-0160).
        .merge(http::config_channels_router(
            config_trees.clone(),
            http::DraftNodes::new(Arc::new(
                pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
            )),
            admin.clone(),
            clock(),
            Arc::new(NoopAuditRecorder),
        ));
    (router, config_trees, groups, admin)
}

/// Each store a write reached and its outcome, in the order the response lists them.
pub(crate) fn outcomes(body: &serde_json::Value) -> Vec<(String, String)> {
    body["stores"]
        .as_array()
        .expect("a list of stores")
        .iter()
        .map(|store| {
            (
                store["store_id"].as_str().unwrap_or_default().to_owned(),
                store["outcome"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

pub(crate) const LOCKOUT_ATTEMPTS: &str = "session.lockout_attempts";

/// A write of `value` for the whole-number setting `setting_key`, for every store of the tenant.
pub(crate) fn put_number(setting_key: &str, value: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "setting_key": setting_key,
        "scope": "SETTING_SCOPE_TENANT",
        "scope_id": tenant().as_ulid().to_string(),
        "value": value,
    })
}

/// The `session` node a store's Tenant layer carries, if any.
pub(crate) async fn tenant_layer_session(
    config_trees: &FakeConfigTrees,
    store_id: StoreId,
) -> Option<serde_json::Value> {
    tenant_layer_node(config_trees, store_id, "session").await
}

/// What a store is sent: its four layers merged, as the sync path composes them (ADR-0033).
pub(crate) fn sent_to(tree: &ConfigTreeState) -> serde_json::Value {
    pos_cloud::config_tree::merge::merge_layers(&[
        &tree.layers[0],
        &tree.layers[1],
        &tree.layers[2],
        &tree.layers[3],
    ])
}

/// The `node` a store's Tenant layer carries, if any.
pub(crate) async fn tenant_layer_node(
    config_trees: &FakeConfigTrees,
    store_id: StoreId,
    node: &str,
) -> Option<serde_json::Value> {
    let tree = config_trees.load(tenant(), store_id).await.expect("load")?;
    tree.record.layers[0].get(node).cloned()
}
