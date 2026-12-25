// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/settings/country-defaults` writes a pack's values at its country for the tenant,
//! after a preview that writes nothing, and keeps a value the tenant already wrote there
//! ([ADR-0318](../../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 8).

use axum::http::StatusCode;
use tower::ServiceExt;

use super::{VARIANCE_REASON, in_country, variance_reason};
use crate::{
    admin_cookie, get_with_cookie, json_body, post_with_cookie, settings_app, settings_stores,
    tenant,
};

async fn seed(
    router: &axum::Router,
    cookie: &str,
    country: &str,
    dry_run: bool,
) -> (StatusCode, serde_json::Value) {
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "country_code": country,
        "dry_run": dry_run,
    });
    let answered = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/settings/country-defaults",
            &body,
            cookie,
        ))
        .await
        .expect("route the seed");
    let status = answered.status();
    (status, json_body(answered).await)
}

#[tokio::test]
async fn a_preview_writes_nothing_and_the_seed_reaches_every_store_in_the_country() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [first, second, third] = settings_stores();
    in_country(&config_trees, first, "VN");
    in_country(&config_trees, second, "JP");
    in_country(&config_trees, third, "VN");

    let (status, preview) = seed(&router, &cookie, "vn", true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["country_code"], "VN");
    let names = |answer: &serde_json::Value, field: &str| {
        answer[field]
            .as_array()
            .is_some_and(|keys| keys.iter().any(|key| key == VARIANCE_REASON))
    };
    assert!(names(&preview, "applied"), "{preview}");
    assert_eq!(
        preview["reached_store_ids"],
        serde_json::json!([first.to_string(), third.to_string()])
    );
    assert_eq!(preview["stores"], serde_json::json!([]));
    assert_eq!(
        variance_reason(&config_trees, first).await,
        None,
        "a preview writes nothing"
    );

    let (status, seeded) = seed(&router, &cookie, "VN", false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(names(&seeded, "applied"), "{seeded}");
    for store in [first, third] {
        assert_eq!(
            variance_reason(&config_trees, store).await,
            Some(serde_json::json!(20_000))
        );
    }
    assert_eq!(
        variance_reason(&config_trees, second).await,
        None,
        "Japan is not reached"
    );

    let listed = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/settings?tenant_id={}", tenant().as_ulid()),
                &cookie,
            ))
            .await
            .expect("route the list"),
    )
    .await;
    let written = listed["values"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|value| value["setting_key"] == VARIANCE_REASON)
        .cloned()
        .unwrap_or_default();
    assert_eq!(written["scope"], "SETTING_SCOPE_COUNTRY");
    assert_eq!(written["pack_country_code"], "VN", "marked as the pack's");

    let (_, again) = seed(&router, &cookie, "VN", false).await;
    assert_eq!(again["applied"], serde_json::json!([]), "{again}");
    assert!(names(&again, "kept"), "{again}");
}

#[tokio::test]
async fn a_country_with_no_pack_or_a_malformed_code_is_refused() {
    let (router, _, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    assert_eq!(
        seed(&router, &cookie, "AQ", true).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        seed(&router, &cookie, "VNM", true).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn each_store_is_listed_with_the_country_it_published() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [first, second, third] = settings_stores();
    in_country(&config_trees, first, "vn");
    in_country(&config_trees, second, "JP");
    let uri = format!(
        "/admin/settings/store-countries?tenant_id={}",
        tenant().as_ulid()
    );
    let listed = router
        .clone()
        .oneshot(get_with_cookie(&uri, &cookie))
        .await
        .expect("route the read");
    assert_eq!(listed.status(), StatusCode::OK);
    assert_eq!(
        json_body(listed).await["stores"],
        serde_json::json!([
            { "store_id": first.to_string(), "country_code": "VN" },
            { "store_id": second.to_string(), "country_code": "JP" },
            { "store_id": third.to_string() },
        ]),
        "a store with no published locale names no country"
    );
}
