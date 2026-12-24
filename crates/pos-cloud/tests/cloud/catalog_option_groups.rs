// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A modifier group's options and item assignments through the console API
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)):
//! authored, kept by an older console's edit, and refused when they break a rule.

use axum::http::StatusCode;
use pos_cloud::auth::admin::AdminRole;
use tower::ServiceExt;

use crate::{
    FakeCatalog, admin_cookie, catalog_app, json_body, patch_with_etag, post_with_cookie,
    provisioned_admin, role_session_cookie, ulid_text,
};

/// One "Size" group: required on the Margherita, optional on the Marinara, with the 40 cm at the
/// item's price plus 50,000 and preselected 30 cm.
fn size_group(tenant: &str) -> serde_json::Value {
    serde_json::json!({
        "tenant_id": tenant,
        "name": "Size",
        "min_select": 1,
        "max_select": 1,
        "pricing_mode": "GROUP_PRICING_MODE_SUM",
        "name_translations": { "vi": "Cỡ" },
        "options": [
            { "menu_item_id": ulid_text(601), "price_mode": "OPTION_PRICE_MODE_INHERIT",
              "preselected": true, "sort": 0 },
            { "menu_item_id": ulid_text(602), "price_mode": "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT",
              "price_amount": 50_000, "sort": 1 },
        ],
        "assignments": [
            { "menu_item_id": ulid_text(500), "sort": 0 },
            { "menu_item_id": ulid_text(501), "min_select": 0, "sort": 1 },
        ],
    })
}

#[tokio::test]
async fn one_group_is_required_on_one_item_and_optional_on_another_and_an_older_edit_keeps_it() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);

    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/modifier-groups",
            &size_group(&tenant),
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json_body(created).await;
    assert_eq!(created["options"][1]["price_amount"], 50_000);
    assert_eq!(created["assignments"][1]["min_select"], 0);
    // The legacy lists follow the options and assignments, for an older reader.
    assert_eq!(created["member_item_ids"][1], ulid_text(602));
    assert_eq!(created["attached_item_ids"][1], ulid_text(501));
    let etag = created["etag"].as_str().expect("an etag").to_owned();
    let group_id = created["modifier_group_id"]
        .as_str()
        .expect("an id")
        .to_owned();

    // An older console renames it and sends only the legacy lists: the prices and overrides stay.
    let renamed = router
        .clone()
        .oneshot(patch_with_etag(
            &format!("/admin/catalog/modifier-groups/{group_id}"),
            &serde_json::json!({
                "tenant_id": tenant,
                "name": "Pizza size",
                "min_select": 1,
                "max_select": 1,
                "member_item_ids": [ulid_text(601), ulid_text(602)],
                "attached_item_ids": [ulid_text(500), ulid_text(501)],
                "status": "active",
            }),
            &cookie,
            &etag,
        ))
        .await
        .expect("route update");
    assert_eq!(renamed.status(), StatusCode::OK);
    let renamed = json_body(renamed).await;
    assert_eq!(renamed["name"], "Pizza size");
    assert_eq!(renamed["options"][1]["price_amount"], 50_000);
    assert_eq!(renamed["options"][0]["preselected"], true);
    assert_eq!(renamed["assignments"][1]["min_select"], 0);
    assert_eq!(renamed["name_translations"]["vi"], "Cỡ");
}

#[tokio::test]
async fn a_price_mode_without_its_amount_is_refused_naming_the_field() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let mut body = size_group(&tenant);
    body["options"][1]["price_amount"] = serde_json::Value::Null;

    let refused = router
        .oneshot(post_with_cookie(
            "/admin/catalog/modifier-groups",
            &body,
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let refused = json_body(refused).await;
    assert!(
        refused.to_string().contains("options[1].price_mode"),
        "the refusal names the field: {refused}"
    );
}

#[tokio::test]
async fn an_option_that_would_offer_itself_is_refused() {
    let router = catalog_app(provisioned_admin(), FakeCatalog::default());
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    // Coke (700) offers Ice (701).
    let ice = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/modifier-groups",
            &serde_json::json!({
                "tenant_id": tenant, "name": "Ice", "max_select": 1,
                "member_item_ids": [ulid_text(701)], "attached_item_ids": [ulid_text(700)],
            }),
            &cookie,
        ))
        .await
        .expect("route create ice");
    assert_eq!(ice.status(), StatusCode::CREATED);

    // Ice offering Coke would loop.
    let back = router
        .oneshot(post_with_cookie(
            "/admin/catalog/modifier-groups",
            &serde_json::json!({
                "tenant_id": tenant, "name": "Back", "max_select": 1,
                "member_item_ids": [ulid_text(700)], "attached_item_ids": [ulid_text(701)],
            }),
            &cookie,
        ))
        .await
        .expect("route create loop");
    assert_eq!(back.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

/// An Admin holds `console.catalog.negative_option_price` by default (ADR-0301): "No cheese" at the
/// item's price minus 10,000 is stored, and a rename that keeps it is too.
#[tokio::test]
async fn an_admin_may_set_an_option_price_that_takes_money_off_and_keep_it() {
    let admin = provisioned_admin();
    let cookie = role_session_cookie(&admin, AdminRole::Admin, "admin-token").await;
    let router = catalog_app(admin, FakeCatalog::default());
    let tenant = ulid_text(1);
    let mut body = size_group(&tenant);
    body["options"][1]["price_amount"] = serde_json::json!(-10_000);

    let created = router
        .clone()
        .oneshot(post_with_cookie(
            "/admin/catalog/modifier-groups",
            &body,
            &cookie,
        ))
        .await
        .expect("route create");
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json_body(created).await;
    assert_eq!(created["options"][1]["price_amount"], -10_000);
    let etag = created["etag"].as_str().expect("an etag").to_owned();
    let group_id = created["modifier_group_id"]
        .as_str()
        .expect("an id")
        .to_owned();

    body["name"] = serde_json::json!("Cheese");
    body["status"] = serde_json::json!("active");
    let kept = router
        .oneshot(patch_with_etag(
            &format!("/admin/catalog/modifier-groups/{group_id}"),
            &body,
            &cookie,
            &etag,
        ))
        .await
        .expect("route update");
    assert_eq!(kept.status(), StatusCode::OK);
    assert_eq!(json_body(kept).await["options"][1]["price_amount"], -10_000);
}
