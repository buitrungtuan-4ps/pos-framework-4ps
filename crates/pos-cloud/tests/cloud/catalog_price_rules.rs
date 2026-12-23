// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A menu's channel price rules through the console API
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)).

use axum::http::StatusCode;
use tower::ServiceExt;

use crate::{
    FakeCatalog, admin_cookie, catalog_app, delete_with_cookie, get_with_cookie, json_body,
    post_with_cookie, provisioned_admin, put_with_cookie, ulid_text,
};

#[tokio::test]
async fn a_channel_rule_is_set_listed_refused_when_chained_and_removed() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let menu = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/menus",
            &serde_json::json!({ "tenant_id": tenant, "name": "Brand" }),
            &cookie,
        ))
        .await
        .expect("route create menu");
    let menu_id = json_body(menu).await["menu_id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let rule_path = |channel: &str| format!("/admin/catalog/menus/{menu_id}/price-rules/{channel}");

    // Delivery at dine-in plus 18 %, rounded to 1,000.
    let set = router
        .clone()
        .oneshot(put_with_cookie(
            &rule_path("SALES_CHANNEL_DELIVERY"),
            &serde_json::json!({
                "tenant_id": tenant, "base_sales_channel": "SALES_CHANNEL_DINE_IN",
                "adjust_mode": "PRICE_ADJUST_MODE_PLUS_PERCENT", "bps": 1_800, "rounding_step": 1_000,
            }),
            &cookie,
        ))
        .await
        .expect("route put");
    assert_eq!(set.status(), StatusCode::OK);

    let listed = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/catalog/menus/{menu_id}/price-rules?tenant_id={tenant}"),
            &cookie,
        ))
        .await
        .expect("route list");
    let listed = json_body(listed).await;
    assert_eq!(listed[0]["bps"], 1_800);

    // Take-away derived from delivery would chain a derived base: refused, naming why.
    let chained = router
        .clone()
        .oneshot(put_with_cookie(
            &rule_path("SALES_CHANNEL_TAKEAWAY"),
            &serde_json::json!({
                "tenant_id": tenant, "base_sales_channel": "SALES_CHANNEL_DELIVERY",
                "adjust_mode": "PRICE_ADJUST_MODE_NONE",
            }),
            &cookie,
        ))
        .await
        .expect("route put chained");
    assert_eq!(chained.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        json_body(chained)
            .await
            .to_string()
            .contains("a base must be typed")
    );

    // A percentage with no bps is refused.
    let unfit = router
        .clone()
        .oneshot(put_with_cookie(
            &rule_path("SALES_CHANNEL_QR"),
            &serde_json::json!({
                "tenant_id": tenant, "base_sales_channel": "SALES_CHANNEL_DINE_IN",
                "adjust_mode": "PRICE_ADJUST_MODE_PLUS_PERCENT",
            }),
            &cookie,
        ))
        .await
        .expect("route put unfit");
    assert_eq!(unfit.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let removed = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!("{}?tenant_id={tenant}", rule_path("SALES_CHANNEL_DELIVERY")),
            &cookie,
        ))
        .await
        .expect("route delete");
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    let again = router
        .oneshot(delete_with_cookie(
            &format!("{}?tenant_id={tenant}", rule_path("SALES_CHANNEL_DELIVERY")),
            &cookie,
        ))
        .await
        .expect("route delete again");
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}
