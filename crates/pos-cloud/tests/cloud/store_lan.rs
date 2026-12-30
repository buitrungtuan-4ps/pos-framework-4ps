// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN CA's routes (ADR-0281): activation hands a box that sends its public key an
//! intermediate, a store server renews over `/sync` with its own device credential only, and the
//! console reads the root's fingerprint and each store's mode and intermediate expiry.

use std::sync::Arc;

use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use pos_cloud::activation::hash_code;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::auth::apikey::Scope;
use pos_cloud::http;
use pos_cloud::keys::EnvironmentKeys;
use pos_cloud::store_lan_ca::authority::{
    IssuerOf, MemoryStoreLanCa, StoreLanAuthority, StoreLanCa,
};
use pos_core::activation::ActivationCode;
use pos_proto::ids::{DeviceId, StoreId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use rcgen::{KeyPair, PKCS_ECDSA_P256_SHA256};
use tower::ServiceExt;

use crate::{
    FakeActivations, FakeAdmin, FakeConfigTrees, FakeKeys, FakeRegistry, FakeSettings,
    FakeStoreGroups, NOW_MS, clock, get_with_cookie, issue_device_credential, issue_store_key,
    json_body, post_json, post_json_bearer, provisioned_admin, role_session_cookie, seed_store,
    store_id, tenant,
};

fn ca() -> Arc<dyn StoreLanCa> {
    Arc::new(StoreLanAuthority::new(
        EnvironmentKeys::new([(1, [7; 32])]).expect("a throwaway environment key"),
        MemoryStoreLanCa::default(),
        clock(),
        "Test deployment",
    ))
}

fn public_key() -> String {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).expect("a throwaway store key");
    STANDARD.encode(key.public_key_raw())
}

/// A cloud that names no cell.
struct NoCell;

impl pos_cloud_devices::routes::ActivationCell for NoCell {
    fn issuing_cell_id(&self) -> Option<String> {
        None
    }

    fn is_this_cell(&self, _cell_id: &str) -> bool {
        true
    }

    fn cell_base_url(&self, _cell_id: &str) -> Option<String> {
        None
    }
}

fn other_store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x0ADB))
}

#[tokio::test]
async fn a_box_that_sends_its_key_is_activated_with_an_intermediate_and_one_that_does_not_without()
{
    let ca = ca();
    for (byte, key) in [(31_u8, Some(public_key())), (32, None)] {
        let code = ActivationCode::from_entropy([byte; pos_core::activation::PAYLOAD_LEN]);
        let device = DeviceId::new(Ulid::from_u128(u128::from(byte)));
        let activations =
            FakeActivations::with_issued(hash_code(&code), tenant(), store_id(), device);
        let router = pos_cloud_devices::routes::activation_router_issuing(
            activations,
            FakeAdmin::default(),
            clock(),
            Arc::new(NoopAuditRecorder),
            Arc::new(NoCell),
            Arc::new(IssuerOf(Arc::clone(&ca))),
        );
        let mut body = serde_json::json!({ "code": code.as_str() });
        if let Some(key) = &key {
            body["store_lan_public_key"] = serde_json::json!(key);
        }
        let response = router
            .oneshot(post_json("/activate", &body))
            .await
            .expect("route the exchange");
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = json_body(response).await;
        if key.is_some() {
            let grant = &body["store_lan"];
            assert!(
                grant["intermediate_pem"]
                    .as_str()
                    .is_some_and(|pem| pem.starts_with("-----BEGIN CERTIFICATE-----")),
                "{body}"
            );
            assert!(grant["root_pem"].is_string());
            assert_eq!(grant["root_fingerprint"].as_str().map(str::len), Some(39));
            assert!(grant["intermediate_expiry_time"].as_i64() > Some(NOW_MS));
        } else {
            assert!(body.get("store_lan").is_none(), "{body}");
        }
    }
}

#[tokio::test]
async fn a_bad_key_never_costs_a_box_its_activation() {
    let code = ActivationCode::from_entropy([33; pos_core::activation::PAYLOAD_LEN]);
    let device = DeviceId::new(Ulid::from_u128(33));
    let activations = FakeActivations::with_issued(hash_code(&code), tenant(), store_id(), device);
    let router = pos_cloud_devices::routes::activation_router_issuing(
        activations.clone(),
        FakeAdmin::default(),
        clock(),
        Arc::new(NoopAuditRecorder),
        Arc::new(NoCell),
        Arc::new(IssuerOf(ca())),
    );
    let response = router
        .oneshot(post_json(
            "/activate",
            &serde_json::json!({ "code": code.as_str(), "store_lan_public_key": "bm90IGEga2V5" }),
        ))
        .await
        .expect("route the exchange");
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = json_body(response).await;
    assert!(body["credential"].is_string());
    assert!(body.get("store_lan").is_none(), "{body}");
    assert_eq!(activations.minted(), 1);
}

/// The device counts the console reads, fixed for a test.
#[derive(Clone, Default)]
struct Counts(Vec<store_postgres::StoreLanDeviceRow>);

impl http::StoreLanDevices for Counts {
    async fn store_lan_devices(
        &self,
        _tenant_id: pos_proto::ids::TenantId,
    ) -> Result<Vec<store_postgres::StoreLanDeviceRow>, String> {
        Ok(self.0.clone())
    }
}

fn renewal_router(keys: FakeKeys, ca: Option<Arc<dyn StoreLanCa>>) -> axum::Router {
    http::store_lan_router(
        (ca, Counts::default()),
        keys,
        FakeSettings::default(),
        FakeRegistry::default(),
        (FakeStoreGroups::default(), FakeConfigTrees::default()),
        FakeAdmin::default(),
        clock(),
    )
}

#[tokio::test]
async fn only_the_stores_own_device_credential_renews_its_intermediate() {
    let keys = FakeKeys::default();
    let device = issue_device_credential(&keys, tenant(), store_id());
    let store_key = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);
    let router = renewal_router(keys, Some(ca()));
    let renew = |store: StoreId, token: String, key: String| {
        let router = router.clone();
        async move {
            router
                .oneshot(post_json_bearer(
                    &format!("/sync/stores/{store}/store-lan-intermediate"),
                    &serde_json::json!({ "store_lan_public_key": key }),
                    &token,
                ))
                .await
                .expect("route the renewal")
        }
    };

    let renewed = renew(store_id(), device.clone(), public_key()).await;
    assert_eq!(renewed.status(), StatusCode::OK);
    let body = json_body(renewed).await;
    assert!(body["intermediate_pem"].is_string(), "{body}");

    let by_api_key = renew(store_id(), store_key, public_key()).await;
    assert_eq!(by_api_key.status(), StatusCode::FORBIDDEN);
    let for_another_store = renew(other_store(), device.clone(), public_key()).await;
    assert_eq!(for_another_store.status(), StatusCode::FORBIDDEN);
    let bad_key = renew(store_id(), device, STANDARD.encode([4_u8; 10])).await;
    assert_eq!(bad_key.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_cloud_with_no_environment_key_answers_renewal_with_unavailable() {
    let keys = FakeKeys::default();
    let device = issue_device_credential(&keys, tenant(), store_id());
    let response = renewal_router(keys, None)
        .oneshot(post_json_bearer(
            &format!("/sync/stores/{}/store-lan-intermediate", store_id()),
            &serde_json::json!({ "store_lan_public_key": public_key() }),
            &device,
        ))
        .await
        .expect("route the renewal");
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn the_console_reads_the_root_and_each_stores_mode_and_expiry() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Viewer, "viewer-lan-token").await;
    let registry = FakeRegistry::default();
    seed_store(&registry, tenant(), store_id(), true);
    seed_store(&registry, tenant(), other_store(), true);
    let settings = FakeSettings::default();
    pos_cloud::settings::SettingsStore::put(
        &settings,
        tenant(),
        &pos_cloud::settings::SettingValue {
            setting_key: "store_lan_tls.mode".to_owned(),
            scope: Open::from_known(pos_proto::settings::SettingScope::Store),
            scope_id: store_id().to_string(),
            value: serde_json::json!("STORE_LAN_TLS_MODE_OFFERED"),
            update_time: Timestamp::from_milliseconds_since_epoch(NOW_MS).expect("valid"),
            pack_country_code: None,
        },
    )
    .await
    .expect("write the mode");
    let ca = ca();
    let counts = Counts(vec![store_postgres::StoreLanDeviceRow {
        store_id: store_id().to_string(),
        http: 2,
        https: 5,
        reported_at_ms: NOW_MS,
    }]);
    let router = http::store_lan_router(
        (Some(Arc::clone(&ca)), counts),
        FakeKeys::default(),
        settings,
        registry,
        (FakeStoreGroups::default(), FakeConfigTrees::default()),
        admin,
        clock(),
    );
    let uri = format!("/admin/store-lan-tls?tenant_id={}", tenant());

    let before = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(&uri, &cookie))
            .await
            .expect("route the read"),
    )
    .await;
    assert!(before["root"].is_null(), "{before}");

    let grant = ca
        .issue(tenant(), store_id(), public_key())
        .await
        .expect("issue");
    let response = router
        .oneshot(get_with_cookie(&uri, &cookie))
        .await
        .expect("route the read");
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["root"]["fingerprint"], grant.root_fingerprint);
    assert_eq!(
        body["root"]["fingerprint_sha256"].as_str().map(str::len),
        Some(95)
    );
    let stores = body["stores"].as_array().cloned().unwrap_or_default();
    assert_eq!(stores.len(), 2, "{body}");
    let mine = stores
        .iter()
        .find(|store| store["store_id"] == store_id().to_string())
        .cloned()
        .unwrap_or_default();
    assert_eq!(mine["mode"], "STORE_LAN_TLS_MODE_OFFERED");
    assert_eq!(
        mine["intermediate_expiry_time"].as_i64(),
        Some(grant.intermediate_expiry_time)
    );
    assert_eq!(mine["http_device_count"], 2);
    assert_eq!(mine["https_device_count"], 5);
    assert_eq!(mine["device_counts_reported_time"], NOW_MS);
    let other = stores
        .iter()
        .find(|store| store["store_id"] == other_store().to_string())
        .cloned()
        .unwrap_or_default();
    assert_eq!(other["mode"], "STORE_LAN_TLS_MODE_OFF");
    assert!(other["intermediate_expiry_time"].is_null());
    assert_eq!(other["http_device_count"], 0);
    assert!(other["device_counts_reported_time"].is_null());
}

#[tokio::test]
async fn the_store_list_needs_a_session() {
    let response = renewal_router(FakeKeys::default(), Some(ca()))
        .oneshot(crate::get(
            &format!("/admin/store-lan-tls?tenant_id={}", tenant()),
            None,
        ))
        .await
        .expect("route the read");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
