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

/// A new menu's id.
async fn brand_menu(router: &axum::Router, cookie: &str, tenant: &str) -> String {
    let menu = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/menus",
            &serde_json::json!({ "tenant_id": tenant, "name": "Brand" }),
            cookie,
        ))
        .await
        .expect("route create menu");
    json_body(menu).await["menu_id"]
        .as_str()
        .expect("an id")
        .to_owned()
}

/// ADR-0300 decision 2: a price list's rule sits beside its channel's, keyed by its code, with the
/// same typed-base rule, and goes on its own.
#[tokio::test]
async fn a_price_list_s_rule_sits_beside_its_channel_s_and_is_removed_on_its_own() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let menu_id = brand_menu(&router, &cookie, &tenant).await;
    let delivery = format!("/admin/catalog/menus/{menu_id}/price-rules/SALES_CHANNEL_DELIVERY");
    let put = |body: serde_json::Value| {
        router
            .clone()
            .oneshot(put_with_cookie(&delivery, &body, &cookie))
    };
    let percent = |list: Option<&str>, base: &str, bps: i32| {
        let mut body = serde_json::json!({
            "tenant_id": tenant, "base_sales_channel": base,
            "adjust_mode": "PRICE_ADJUST_MODE_PLUS_PERCENT", "bps": bps, "rounding_step": 1_000,
        });
        if let Some(list) = list {
            body["price_list_code"] = serde_json::json!(list);
        }
        body
    };
    let channel = put(percent(None, "SALES_CHANNEL_DINE_IN", 1_800))
        .await
        .expect("route put");
    assert_eq!(channel.status(), StatusCode::OK);
    let listed = put(percent(Some("APP_A"), "SALES_CHANNEL_DINE_IN", 2_000))
        .await
        .expect("route put list");
    assert_eq!(listed.status(), StatusCode::OK);
    assert_eq!(json_body(listed).await["price_list_code"], "APP_A");

    let malformed = put(percent(Some("app a"), "SALES_CHANNEL_DINE_IN", 2_000))
        .await
        .expect("route put malformed");
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);
    // Take-away derived on this menu, so a list cannot start from it.
    let takeaway = router
        .clone()
        .oneshot(put_with_cookie(
            &format!("/admin/catalog/menus/{menu_id}/price-rules/SALES_CHANNEL_TAKEAWAY"),
            &serde_json::json!({
                "tenant_id": tenant, "base_sales_channel": "SALES_CHANNEL_DINE_IN",
                "adjust_mode": "PRICE_ADJUST_MODE_NONE",
            }),
            &cookie,
        ))
        .await
        .expect("route put takeaway");
    assert_eq!(takeaway.status(), StatusCode::OK);
    let chained = put(percent(Some("APP_B"), "SALES_CHANNEL_TAKEAWAY", 2_000))
        .await
        .expect("route put chained");
    assert_eq!(chained.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let rules = router
        .clone()
        .oneshot(get_with_cookie(
            &format!("/admin/catalog/menus/{menu_id}/price-rules?tenant_id={tenant}"),
            &cookie,
        ))
        .await
        .expect("route list");
    let rules = json_body(rules).await;
    let keys: Vec<String> = rules
        .as_array()
        .expect("a list")
        .iter()
        .map(|rule| format!("{}/{}", rule["sales_channel"], rule["price_list_code"]))
        .collect();
    assert_eq!(
        keys,
        [
            r#""SALES_CHANNEL_DELIVERY"/null"#,
            r#""SALES_CHANNEL_DELIVERY"/"APP_A""#,
            r#""SALES_CHANNEL_TAKEAWAY"/null"#,
        ]
    );

    let removed = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!("{delivery}?tenant_id={tenant}&price_list_code=APP_A"),
            &cookie,
        ))
        .await
        .expect("route delete");
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
    let channel_kept = router
        .oneshot(delete_with_cookie(
            &format!("{delivery}?tenant_id={tenant}"),
            &cookie,
        ))
        .await
        .expect("route delete channel");
    assert_eq!(
        channel_kept.status(),
        StatusCode::NO_CONTENT,
        "the channel's rule was still there"
    );
}

/// ADR-0302 decision 3: a price list's rule may start from its own channel's typed price, but not
/// while a channel rule derives that channel, and a channel rule may not then derive it.
#[tokio::test]
async fn a_price_list_s_rule_may_start_from_its_own_channel_s_typed_price() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let menu_id = brand_menu(&router, &cookie, &tenant).await;
    let delivery = format!("/admin/catalog/menus/{menu_id}/price-rules/SALES_CHANNEL_DELIVERY");
    let put = |list: Option<&str>, base: &str| {
        let mut body = serde_json::json!({
            "tenant_id": tenant, "base_sales_channel": base,
            "adjust_mode": "PRICE_ADJUST_MODE_PLUS_PERCENT", "bps": 200, "rounding_step": 1_000,
        });
        if let Some(list) = list {
            body["price_list_code"] = serde_json::json!(list);
        }
        router
            .clone()
            .oneshot(put_with_cookie(&delivery, &body, &cookie))
    };
    let own = put(Some("APP_A"), "SALES_CHANNEL_DELIVERY")
        .await
        .expect("route put list");
    assert_eq!(
        own.status(),
        StatusCode::OK,
        "Delivery for APP_A = Delivery + 2 %"
    );
    let itself = put(None, "SALES_CHANNEL_DELIVERY")
        .await
        .expect("route put channel");
    assert_eq!(
        itself.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "a channel cannot follow itself"
    );
    let derives_the_base = put(None, "SALES_CHANNEL_DINE_IN")
        .await
        .expect("route put channel rule");
    assert_eq!(
        derives_the_base.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "delivery is APP_A's base, so it stays typed"
    );
}
