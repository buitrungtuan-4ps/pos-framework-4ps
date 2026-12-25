// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A value written for a country reaches the tenant's stores whose published `locale` names it,
//! wins over the brand and yields to the store
//! ([ADR-0318](../../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)).

use axum::http::StatusCode;
use pos_proto::ids::StoreId;
use tower::ServiceExt;

use super::{VARIANCE_REASON, apply_presets, in_country, names, variance_reason};
use crate::{
    admin_cookie, get_with_cookie, json_body, outcomes, put_with_cookie, settings_app,
    settings_brand, settings_stores, tenant,
};

const NO_SHIFT_SELLING: &str = "shift.no_shift_selling";

fn put(scope: &str, scope_id: &str, value: &str) -> serde_json::Value {
    serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "setting_key": NO_SHIFT_SELLING,
        "scope": scope,
        "scope_id": scope_id,
        "value": value,
    })
}

/// What `store` runs for `shift.no_shift_selling`, and the scope and id it comes from.
async fn runs(router: &axum::Router, cookie: &str, store: StoreId) -> (String, String, String) {
    let uri = format!(
        "/admin/settings/effective?tenant_id={}&store_id={store}",
        tenant().as_ulid()
    );
    let body = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(&uri, cookie))
            .await
            .expect("route"),
    )
    .await;
    let setting = body["settings"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|setting| setting["setting_key"] == NO_SHIFT_SELLING)
        .cloned()
        .unwrap_or_else(|| panic!("the store runs the setting: {body}"));
    let text = |field: &str| setting[field].as_str().unwrap_or_default().to_owned();
    (text("value"), text("scope"), text("scope_id"))
}

#[tokio::test]
async fn a_country_value_reaches_the_stores_in_that_country_over_their_brand() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [first, second, third] = settings_stores();
    in_country(&config_trees, first, "VN");
    in_country(&config_trees, second, "JP");
    in_country(&config_trees, third, "vn");

    let brand = settings_brand().to_string();
    for (scope, scope_id, value) in [
        (
            "SETTING_SCOPE_BRAND",
            brand.as_str(),
            "NO_SHIFT_SELLING_ALLOW",
        ),
        ("SETTING_SCOPE_COUNTRY", "vn", "NO_SHIFT_SELLING_REFUSE"),
    ] {
        let written = router
            .clone()
            .oneshot(put_with_cookie(
                "/admin/settings",
                &put(scope, scope_id, value),
                &cookie,
            ))
            .await
            .expect("route the write");
        assert_eq!(written.status(), StatusCode::OK);
        if scope == "SETTING_SCOPE_COUNTRY" {
            let reached: Vec<String> = outcomes(&json_body(written).await)
                .into_iter()
                .map(|(store, _)| store)
                .collect();
            assert_eq!(
                reached,
                vec![first.to_string(), third.to_string()],
                "both stores in Vietnam, whatever case their locale wrote the code in"
            );
        }
    }

    let vietnam = (
        "NO_SHIFT_SELLING_REFUSE".to_owned(),
        "SETTING_SCOPE_COUNTRY".to_owned(),
        "VN".to_owned(),
    );
    assert_eq!(
        runs(&router, &cookie, first).await,
        vietnam,
        "the country wins over the brand"
    );
    assert_eq!(runs(&router, &cookie, third).await, vietnam);
    assert_eq!(
        runs(&router, &cookie, second).await.1,
        "SETTING_SCOPE_BRAND",
        "a Japanese store keeps its brand's value"
    );

    let own = put(
        "SETTING_SCOPE_STORE",
        &first.to_string(),
        "NO_SHIFT_SELLING_ALLOW",
    );
    let written = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &own, &cookie))
        .await
        .expect("route the write");
    assert_eq!(written.status(), StatusCode::OK);
    assert_eq!(runs(&router, &cookie, first).await.1, "SETTING_SCOPE_STORE");
}

#[tokio::test]
async fn a_country_is_written_by_its_code_and_may_be_written_before_a_store_is_there() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [first, _, _] = settings_stores();
    in_country(&config_trees, first, "VN");

    let refused = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &put("SETTING_SCOPE_COUNTRY", "VNM", "NO_SHIFT_SELLING_REFUSE"),
            &cookie,
        ))
        .await
        .expect("route the write");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let body = json_body(refused).await;
    assert!(body.to_string().contains("INVALID_FORMAT"), "{body}");

    let ahead = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &put("SETTING_SCOPE_COUNTRY", "IN", "NO_SHIFT_SELLING_REFUSE"),
            &cookie,
        ))
        .await
        .expect("route the write");
    assert_eq!(ahead.status(), StatusCode::OK);
    assert!(
        outcomes(&json_body(ahead).await).is_empty(),
        "no store is in India yet"
    );
    assert_eq!(
        runs(&router, &cookie, first).await.0,
        "NO_SHIFT_SELLING_ALLOW",
        "a Vietnamese store runs the default"
    );
}

#[tokio::test]
async fn a_new_store_inherits_its_countrys_value_rather_than_a_copy_of_the_pack() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [_, _, third] = settings_stores();
    in_country(&config_trees, third, "VN");
    let mut country = put("SETTING_SCOPE_COUNTRY", "VN", "unused");
    country["setting_key"] = serde_json::json!(VARIANCE_REASON);
    country["value"] = serde_json::json!(30_000);
    let written = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &country, &cookie))
        .await
        .expect("route the write");
    assert_eq!(written.status(), StatusCode::OK);

    let applied = apply_presets(&router, &cookie, third).await;
    assert!(
        !names(&applied, VARIANCE_REASON),
        "the Vietnam pack's 20,000 is not copied over the tenant's Vietnam value: {applied}"
    );
    assert_eq!(
        variance_reason(&config_trees, third).await,
        Some(serde_json::json!(30_000))
    );
}
