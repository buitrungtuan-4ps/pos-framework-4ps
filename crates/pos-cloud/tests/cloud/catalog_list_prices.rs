// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A price typed for an item on a price list
//! ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
//! decision 1): authored on the placement, refused when malformed, and kept by an older console's
//! edit. That it prices the list is the shared pricing table's case.

use axum::http::StatusCode;
use tower::ServiceExt;

use crate::{
    FakeCatalog, admin_cookie, catalog_app, json_body, post_with_cookie, provisioned_admin,
    put_with_etag, ulid_text,
};

#[tokio::test]
async fn a_placements_list_prices_are_authored_refused_when_malformed_and_kept() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let (menu_id, item) = (ulid_text(20), ulid_text(30));
    let placements = format!("/admin/catalog/menus/{menu_id}/placements");
    let money = |minor: i64| serde_json::json!({ "currency_code": "VND", "amount_minor": minor });
    let app_a = serde_json::json!([{
        "sales_channel": "SALES_CHANNEL_DELIVERY", "price_list_code": "APP_A",
        "unit_price": money(33_000),
    }]);
    let body = |list_prices: Option<serde_json::Value>| {
        let mut body = serde_json::json!({
            "menu_id": menu_id, "menu_item_id": item, "tenant_id": tenant, "available": true,
            "prices": [{ "sales_channel": "SALES_CHANNEL_DELIVERY", "unit_price": money(35_000) }],
        });
        if let (Some(fields), Some(list_prices)) = (body.as_object_mut(), list_prices) {
            fields.insert("list_prices".to_owned(), list_prices);
        }
        body
    };
    let post = |body: serde_json::Value| {
        router
            .clone()
            .oneshot(post_with_cookie(&placements, &body, &cookie))
    };

    for malformed in [
        serde_json::json!([{ "sales_channel": "SALES_CHANNEL_DELIVERY", "price_list_code": "app_a", "unit_price": money(1) }]),
        serde_json::json!([{ "sales_channel": "SALES_CHANNEL_DELIVERY", "price_list_code": "APP_A", "unit_price": money(-1) }]),
        serde_json::json!([app_a[0], app_a[0]]),
    ] {
        let refused = post(body(Some(malformed.clone()))).await.expect("route");
        assert_eq!(
            refused.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{malformed}"
        );
    }

    let created = post(body(Some(app_a.clone()))).await.expect("route");
    assert_eq!(created.status(), StatusCode::CREATED);
    let etag = created
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("an etag")
        .trim_matches('"')
        .to_owned();
    assert_eq!(json_body(created).await["list_prices"], app_a);

    // An older console's edit names no list prices: the placement keeps them.
    let kept = router
        .clone()
        .oneshot(put_with_etag(
            &format!("{placements}/{item}"),
            &body(None),
            &cookie,
            &etag,
        ))
        .await
        .expect("route");
    assert_eq!(kept.status(), StatusCode::OK);
    let etag = kept
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("an etag")
        .trim_matches('"')
        .to_owned();
    assert_eq!(json_body(kept).await["list_prices"], app_a);

    // `[]` clears them, and a placement with none leaves the field out.
    let cleared = router
        .clone()
        .oneshot(put_with_etag(
            &format!("{placements}/{item}"),
            &body(Some(serde_json::json!([]))),
            &cookie,
            &etag,
        ))
        .await
        .expect("route");
    assert_eq!(cleared.status(), StatusCode::OK);
    assert!(json_body(cleared).await.get("list_prices").is_none());
}
