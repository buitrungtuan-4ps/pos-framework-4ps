// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! An API key names its partner and the networks it may be used from (ADR-0287 decision 2).

use axum::http::StatusCode;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use tower::ServiceExt;

use crate::{
    FakeKeys, FakeRollups, admin_cookie, app_with_admin, get_with_cookie, json_body,
    post_with_cookie, provisioned_admin, tenant,
};

fn router() -> axum::Router {
    http::router(app_with_admin(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        provisioned_admin(),
    ))
}

#[tokio::test]
async fn a_key_keeps_its_partner_and_its_networks_in_canonical_form() {
    let router = router();
    let cookie = admin_cookie(&router).await;
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "scopes": ["place_orders"],
        "label": "  Acme Delivery ",
        "allowed_networks": ["203.0.113.77/24", "2001:db8::1"],
    });
    let created = router
        .clone()
        .oneshot(post_with_cookie("/admin/api-keys", &body, &cookie))
        .await
        .expect("route the provisioning");
    assert_eq!(created.status(), StatusCode::CREATED);

    let list = router
        .oneshot(get_with_cookie(
            &format!("/admin/api-keys?tenant_id={}", tenant().as_ulid()),
            &cookie,
        ))
        .await
        .expect("route the list");
    let list = json_body(list).await;
    let key = &list[0];
    assert_eq!(key["label"], "Acme Delivery");
    assert_eq!(
        key["allowed_networks"],
        serde_json::json!(["203.0.113.0/24", "2001:db8::1/128"])
    );
}

#[tokio::test]
async fn a_bad_network_or_label_is_refused_by_field() {
    let router = router();
    let cookie = admin_cookie(&router).await;
    for (extra, field, reason) in [
        (
            serde_json::json!({"allowed_networks": ["example.com"]}),
            "allowed_networks",
            "INVALID_NETWORK",
        ),
        (
            serde_json::json!({"allowed_networks": ["10.0.0.0/33"]}),
            "allowed_networks",
            "INVALID_NETWORK",
        ),
        (
            serde_json::json!({"label": "   "}),
            "label",
            "INVALID_LABEL",
        ),
    ] {
        let mut body = serde_json::json!({
            "tenant_id": tenant().as_ulid().to_string(),
            "scopes": ["read_rollups"],
        });
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            body.extend(extra.clone());
        }
        let refused = router
            .clone()
            .oneshot(post_with_cookie("/admin/api-keys", &body, &cookie))
            .await
            .expect("route the provisioning");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{extra}");
        let refused = json_body(refused).await;
        let text = refused.to_string();
        assert!(text.contains(field) && text.contains(reason), "{text}");
    }
}
