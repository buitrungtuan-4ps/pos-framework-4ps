// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! An API key names its partner and the networks it may be used from, and rotates with an overlap
//! (ADR-0287 decisions 2 and 4).

use axum::http::StatusCode;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use tower::ServiceExt;

use crate::{
    FakeKeys, FakeRollups, NOW_MS, admin_cookie, app_with_admin, delete_with_cookie, get,
    get_with_cookie, json_body, post_with_cookie, provisioned_admin, store_id, tenant,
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

// --- Rotation (`POST /admin/api-keys/{id}/rotate`, ADR-0287 decision 4) --------------------------

/// Issues a pinned `read_rollups` key and returns its id and token.
async fn issued(router: &axum::Router, cookie: &str) -> (String, String) {
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "scopes": ["read_rollups"],
        "label": "Acme Delivery",
        "allowed_networks": ["203.0.113.0/24"],
    });
    let created = router
        .clone()
        .oneshot(post_with_cookie("/admin/api-keys", &body, cookie))
        .await
        .expect("route the provisioning");
    let created = json_body(created).await;
    (
        created["id"].as_str().unwrap_or_default().to_owned(),
        created["token"].as_str().unwrap_or_default().to_owned(),
    )
}

async fn rollup_status(router: &axum::Router, token: &str) -> StatusCode {
    let ulid = store_id().as_ulid().to_string();
    router
        .clone()
        .oneshot(get(
            &format!("/v1/stores/{ulid}/rollups/daily"),
            Some(token),
        ))
        .await
        .expect("route the read")
        .status()
}

#[tokio::test]
async fn a_rotated_key_hands_over_its_terms_and_the_old_one_stops_after_the_overlap() {
    let router = router();
    let cookie = admin_cookie(&router).await;
    let (old_id, old_token) = issued(&router, &cookie).await;
    assert_ne!(
        rollup_status(&router, &old_token).await,
        StatusCode::UNAUTHORIZED
    );

    let rotated = router
        .clone()
        .oneshot(post_with_cookie(
            &format!("/admin/api-keys/{old_id}/rotate"),
            &serde_json::json!({"overlap_hours": 0}),
            &cookie,
        ))
        .await
        .expect("route the rotation");
    assert_eq!(rotated.status(), StatusCode::CREATED);
    let rotated = json_body(rotated).await;
    assert_eq!(rotated["replaced_id"], old_id.as_str());
    assert_eq!(rotated["replaced_expires_at_ms"], NOW_MS);
    let new_token = rotated["token"].as_str().unwrap_or_default().to_owned();
    assert!(new_token.starts_with("pos_") && new_token != old_token);

    // With no overlap the old key stops now; the new one works.
    assert_eq!(
        rollup_status(&router, &old_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_ne!(
        rollup_status(&router, &new_token).await,
        StatusCode::UNAUTHORIZED
    );

    // The replacement carries the partner, the networks and the scopes.
    let list = router
        .oneshot(get_with_cookie(
            &format!("/admin/api-keys?tenant_id={}", tenant().as_ulid()),
            &cookie,
        ))
        .await
        .expect("route the list");
    let list = json_body(list).await;
    let new = list
        .as_array()
        .and_then(|keys| keys.iter().find(|key| key["id"] == rotated["id"]))
        .cloned()
        .unwrap_or_default();
    assert_eq!(new["label"], "Acme Delivery");
    assert_eq!(
        new["allowed_networks"],
        serde_json::json!(["203.0.113.0/24"])
    );
    assert_eq!(new["scopes"], serde_json::json!(["read_rollups"]));
}

#[tokio::test]
async fn only_a_live_key_rotates_and_the_overlap_is_bounded() {
    let router = router();
    let cookie = admin_cookie(&router).await;
    let (id, _) = issued(&router, &cookie).await;
    let rotate = |id: String, body: serde_json::Value| {
        let router = router.clone();
        let cookie = cookie.clone();
        async move {
            router
                .oneshot(post_with_cookie(
                    &format!("/admin/api-keys/{id}/rotate"),
                    &body,
                    &cookie,
                ))
                .await
                .expect("route the rotation")
                .status()
        }
    };
    assert_eq!(
        rotate(id.clone(), serde_json::json!({"overlap_hours": 169})).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        rotate(id.clone(), serde_json::json!({"expires_at_ms": 1})).await,
        StatusCode::BAD_REQUEST,
        "a replacement cannot be born expired"
    );
    assert_eq!(
        rotate(
            "01J00000000000000000000000".to_owned(),
            serde_json::json!({})
        )
        .await,
        StatusCode::NOT_FOUND
    );
    let revoked = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!("/admin/api-keys/{id}"),
            &cookie,
        ))
        .await
        .expect("route the revoke");
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        rotate(id, serde_json::json!({})).await,
        StatusCode::CONFLICT,
        "a revoked key is replaced by issuing a new one"
    );
}
