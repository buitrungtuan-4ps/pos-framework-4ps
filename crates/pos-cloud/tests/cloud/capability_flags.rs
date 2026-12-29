// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Publishing a store's capability flags.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use tower::ServiceExt as _;

use crate::{
    FakeAdmin, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, admin_cookie, app_all, clock,
    json_body, provisioned_admin, put_with_cookie, store_id, tenant,
};

/// The main app merged with the capability-publish router, sharing one config-tree fake so the test
/// can read back the flags the publish merged onto the Store layer.
pub(crate) fn config_capabilities_app(admin: FakeAdmin, config: FakeConfigTrees) -> axum::Router {
    let app = app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        config.clone(),
        FakeWebhooks::default(),
    );
    http::router(app).merge(http::config_capabilities_router(
        config,
        Arc::new(pos_cloud_config::config_drafts::InMemoryConfigDrafts::new()),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

#[tokio::test]
async fn publishing_capability_flags_merges_the_store_layer_and_rejects_conflicts() {
    let admin = provisioned_admin();
    let config = FakeConfigTrees::default();
    let router = config_capabilities_app(admin, config.clone());
    let cookie = admin_cookie(&router).await;
    let tenant_ulid = tenant().as_ulid().to_string();
    let store_ulid = store_id().as_ulid().to_string();

    let publish = |flags: serde_json::Value| {
        router.clone().oneshot(put_with_cookie(
            "/admin/config/capabilities",
            &serde_json::json!({ "tenant_id": tenant_ulid, "store_id": store_ulid, "flags": flags }),
            &cookie,
        ))
    };

    // First publish sets one flag.
    let first = publish(serde_json::json!({ "tables_enabled": false }))
        .await
        .expect("route first publish");
    assert_eq!(first.status(), StatusCode::OK);

    // Second publish names a different flag — the first must survive (a merge, not a replace).
    let second = publish(serde_json::json!({ "kds_enabled": false }))
        .await
        .expect("route second publish");
    assert_eq!(second.status(), StatusCode::OK);

    let state = config
        .load(tenant(), store_id())
        .await
        .expect("load")
        .expect("a published tree");
    let store_layer = &state.record.layers[2];
    assert_eq!(
        store_layer["tables_enabled"],
        serde_json::json!(false),
        "the flag from the first publish survives the second (merge, not replace)"
    );
    assert_eq!(store_layer["kds_enabled"], serde_json::json!(false));

    // An unknown flag key is refused.
    let unknown = publish(serde_json::json!({ "not_a_flag": true }))
        .await
        .expect("route unknown");
    assert_eq!(unknown.status(), StatusCode::BAD_REQUEST);

    // A §10-invalid combination (pay-first with table service) is a 422, not a stored state.
    let conflict =
        publish(serde_json::json!({ "tables_enabled": true, "pay_first_enabled": true }))
            .await
            .expect("route conflict");
    assert_eq!(conflict.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let violations = json_body(conflict).await;
    assert_eq!(violations["error"]["status"], "UNPROCESSABLE");
    assert!(
        violations["error"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()),
        "the inter-flag rule is reported: {violations}"
    );
}
