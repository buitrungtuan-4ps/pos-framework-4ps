// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/catalog/quote`: a line priced on the menu as authored, as the store would price it
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4).

use axum::http::StatusCode;
use pos_cloud::auth::admin::AdminRole;
use tower::ServiceExt;

use crate::catalog_publish::{catalog_publish_app, publish_menu_prerequisites};
use crate::{
    FakeCatalog, FakeConfigTrees, admin_cookie, get_with_cookie, json_body, post_json,
    post_with_cookie, provisioned_admin, role_session_cookie, ulid_text,
};

/// A Margherita at 150,000 dine-in; a "Size" group offering "Large" at a fixed 50,000; and a
/// "Crust" group on "Large" offering "Cheese crust" at a fixed 30,000, so a choice nests.
/// Answers the menu id, the three item ids and the "Size" group's id.
async fn author_a_menu_with_nested_options(
    router: &axum::Router,
    cookie: &str,
    tenant: &str,
) -> (String, [String; 3], String) {
    let post = |path: String, body: serde_json::Value| {
        let router = router.clone();
        let cookie = cookie.to_owned();
        async move {
            let answer = router
                .oneshot(post_with_cookie(&path, &body, &cookie))
                .await
                .expect("route");
            assert_eq!(answer.status(), StatusCode::CREATED, "{path}");
            json_body(answer).await
        }
    };
    let mut items = Vec::new();
    for name in ["Margherita", "Large", "Cheese crust"] {
        let item = post(
            "/admin/catalog/items".to_owned(),
            serde_json::json!({ "tenant_id": tenant, "name": name, "tax_class_id": ulid_text(7) }),
        )
        .await;
        items.push(item["menu_item_id"].as_str().expect("an id").to_owned());
    }
    let [pizza, large, crust]: [String; 3] = items.try_into().expect("three items");
    let menu = post(
        "/admin/catalog/menus".to_owned(),
        serde_json::json!({ "tenant_id": tenant, "name": "Standard" }),
    )
    .await;
    let menu_id = menu["menu_id"].as_str().expect("a menu id").to_owned();
    post(
        format!("/admin/catalog/menus/{menu_id}/placements"),
        serde_json::json!({
            "menu_id": menu_id, "menu_item_id": pizza, "tenant_id": tenant, "available": true,
            "prices": [{ "sales_channel": "SALES_CHANNEL_DINE_IN", "unit_price": { "currency_code": "VND", "amount_minor": 150_000 } }],
        }),
    )
    .await;
    let size = post(
        "/admin/catalog/modifier-groups".to_owned(),
        serde_json::json!({
            "tenant_id": tenant, "name": "Size", "min_select": 0, "max_select": 1,
            "options": [{ "menu_item_id": large, "price_mode": "OPTION_PRICE_MODE_FIXED", "price_amount": 50_000 }],
            "assignments": [{ "menu_item_id": pizza }],
        }),
    )
    .await;
    post(
        "/admin/catalog/modifier-groups".to_owned(),
        serde_json::json!({
            "tenant_id": tenant, "name": "Crust", "min_select": 0, "max_select": 1,
            "options": [{ "menu_item_id": crust, "price_mode": "OPTION_PRICE_MODE_FIXED", "price_amount": 30_000 }],
            "assignments": [{ "menu_item_id": large }],
        }),
    )
    .await;
    let size = size["modifier_group_id"]
        .as_str()
        .expect("a group id")
        .to_owned();
    (menu_id, [pizza, large, crust], size)
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one authored menu quoted five ways — priced, refused for its options, for an item it \
              does not sell, at a store with no tax table, and for a quantity out of range — and \
              then checked to have written nothing; split, each would author the same menu"
)]
async fn a_line_is_quoted_on_the_menu_as_authored_with_its_nested_options_and_writes_nothing() {
    let router = catalog_publish_app(
        provisioned_admin(),
        FakeCatalog::default(),
        FakeConfigTrees::default(),
    );
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let store = ulid_text(2);
    let (menu_id, [pizza, large, crust], _size) =
        author_a_menu_with_nested_options(&router, &cookie, &tenant).await;
    publish_menu_prerequisites(&router, &cookie, &tenant, &store).await;
    let quote = |store: &str, body: serde_json::Value| {
        let mut request = serde_json::json!({
            "tenant_id": tenant, "store_id": store, "menu_id": menu_id,
            "sales_channel": "SALES_CHANNEL_DINE_IN", "menu_item_id": pizza,
        });
        if let (Some(fields), Some(extra)) = (request.as_object_mut(), body.as_object()) {
            fields.extend(extra.clone());
        }
        router
            .clone()
            .oneshot(post_with_cookie("/admin/catalog/quote", &request, &cookie))
    };
    let minor = |value: &serde_json::Value| value["amount_minor"].as_i64();

    // Two pizzas, each Large with a cheese crust chosen under the Large.
    let quoted = quote(
        &store,
        serde_json::json!({
            "quantity": 2,
            "modifier_choices": [
                { "menu_item_id": large },
                { "menu_item_id": crust, "parent_index": 0 },
            ],
        }),
    )
    .await
    .expect("route the quote");
    assert_eq!(quoted.status(), StatusCode::OK);
    let line = json_body(quoted).await;
    assert_eq!(line["display_name"], "Margherita");
    assert_eq!(line["sales_channel"], "SALES_CHANNEL_DINE_IN");
    assert_eq!(minor(&line["base_unit_price"]), Some(150_000));
    assert_eq!(minor(&line["options_unit_price"]), Some(80_000));
    assert_eq!(minor(&line["unit_price"]), Some(230_000));
    assert_eq!(minor(&line["line_total"]), Some(460_000));
    assert_eq!(line["tax_class_id"], ulid_text(7));
    let numerator = line["tax_rate"]["numerator"].as_i64().expect("a numerator");
    let denominator = line["tax_rate"]["denominator"]
        .as_i64()
        .expect("a denominator");
    assert_eq!(numerator * 10, denominator, "the store's 10% dine-in rate");
    assert_eq!(line["modifier_choices"][0]["menu_item_id"], large);
    assert_eq!(
        minor(&line["modifier_choices"][0]["unit_price"]),
        Some(50_000)
    );
    assert_eq!(line["modifier_choices"][1]["parent_index"], 0);
    assert_eq!(
        minor(&line["modifier_choices"][1]["unit_price"]),
        Some(30_000)
    );

    // What the store would refuse, refused with the reason it would give.
    let unpublished = ulid_text(3);
    for (store_id, body, field, reason) in [
        (
            store.as_str(),
            serde_json::json!({ "modifier_choices": [{ "menu_item_id": large, "quantity": 2 }] }),
            "modifier_choices",
            "INVALID_CHOICES",
        ),
        (
            store.as_str(),
            serde_json::json!({ "menu_item_id": ulid_text(999) }),
            "menu_item_id",
            "NOT_ON_MENU",
        ),
        (
            unpublished.as_str(),
            serde_json::json!({}),
            "store_id",
            "NOT_PUBLISHED",
        ),
    ] {
        let refused = quote(store_id, body).await.expect("route the quote");
        assert_eq!(
            refused.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{reason}"
        );
        let detail = &json_body(refused).await["error"]["details"][0];
        assert_eq!(detail["field"], field);
        assert_eq!(detail["reason"], reason);
    }
    let too_many = quote(&store, serde_json::json!({ "quantity": 1_000 }))
        .await
        .expect("route the quote");
    assert_eq!(too_many.status(), StatusCode::BAD_REQUEST);

    // A quote publishes nothing: the store still has no menu.
    let effective = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/stores/{store}/config?tenant_id={tenant}"),
                &cookie,
            ))
            .await
            .expect("route the config read"),
    )
    .await;
    assert!(effective.to_string().contains("currency_code"));
    assert!(!effective.to_string().contains("Margherita"));
}

#[tokio::test]
async fn a_quote_needs_a_session_and_a_role_that_may_read_prices() {
    let admin = provisioned_admin();
    let router = catalog_publish_app(
        admin.clone(),
        FakeCatalog::default(),
        FakeConfigTrees::default(),
    );
    // The owner logs in first: the login names no email, so it is the only admin when it does.
    let _owner = admin_cookie(&router).await;
    let body = serde_json::json!({
        "tenant_id": ulid_text(1), "store_id": ulid_text(2), "menu_id": ulid_text(10),
        "menu_item_id": ulid_text(500),
    });

    let anonymous = router
        .clone()
        .oneshot(post_json("/admin/catalog/quote", &body))
        .await
        .expect("route the quote");
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    // Prices are T2: a role that reads the catalog but not prices may not quote.
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let by_ops = router
        .oneshot(post_with_cookie("/admin/catalog/quote", &body, &ops))
        .await
        .expect("route the quote");
    assert_eq!(by_ops.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one authored menu previewed with a draft group, a draft rule and a refused draft, \
              then checked to have stored nothing; split, each would author the same menu"
)]
async fn unsaved_drafts_are_priced_for_many_items_at_once_and_nothing_is_stored() {
    let router = catalog_publish_app(
        provisioned_admin(),
        FakeCatalog::default(),
        FakeConfigTrees::default(),
    );
    let cookie = admin_cookie(&router).await;
    let tenant = ulid_text(1);
    let store = ulid_text(2);
    let (menu_id, [pizza, large, crust], size) =
        author_a_menu_with_nested_options(&router, &cookie, &tenant).await;
    publish_menu_prerequisites(&router, &cookie, &tenant, &store).await;
    let preview = |body: serde_json::Value| {
        let mut request = serde_json::json!({
            "tenant_id": tenant, "store_id": store, "menu_id": menu_id,
            "menu_item_ids": [pizza, large],
        });
        if let (Some(fields), Some(extra)) = (request.as_object_mut(), body.as_object()) {
            fields.extend(extra.clone());
        }
        router.clone().oneshot(post_with_cookie(
            "/admin/catalog/quote/drafts",
            &request,
            &cookie,
        ))
    };
    let minor = |value: &serde_json::Value| value["amount_minor"].as_i64();
    let size_draft = |large_price: serde_json::Value| {
        serde_json::json!({
            "modifier_group_id": size,
            "group": {
                "tenant_id": tenant, "name": "Size", "min_select": 0, "max_select": 1,
                "options": [
                    large_price,
                    { "menu_item_id": crust, "price_mode": "OPTION_PRICE_MODE_FREE", "sort": 1 },
                ],
                "assignments": [{ "menu_item_id": pizza }],
            },
        })
    };

    // The Size group as typed, not saved: Large at 60,000 and a free cheese crust.
    let drafted = preview(serde_json::json!({
        "draft_modifier_group": size_draft(serde_json::json!(
            { "menu_item_id": large, "price_mode": "OPTION_PRICE_MODE_FIXED", "price_amount": 60_000, "sort": 0 }
        )),
    }))
    .await
    .expect("route the preview");
    assert_eq!(drafted.status(), StatusCode::OK);
    let drafted = json_body(drafted).await;
    let pizza_row = &drafted["items"][0];
    assert_eq!(pizza_row["menu_item_id"], pizza);
    assert_eq!(minor(&pizza_row["base_unit_price"]), Some(150_000));
    assert_eq!(minor(&pizza_row["line"]["unit_price"]), Some(150_000));
    assert_eq!(pizza_row["options"][0]["menu_item_id"], large);
    assert_eq!(minor(&pizza_row["options"][0]["price"]), Some(60_000));
    assert_eq!(
        minor(&pizza_row["options"][0]["line"]["unit_price"]),
        Some(210_000)
    );
    assert_eq!(minor(&pizza_row["options"][1]["price"]), Some(0));
    // "Large" is sold only as an option, and offers neither option of the group.
    let large_row = &drafted["items"][1];
    assert!(large_row.get("base_unit_price").is_some());
    assert_eq!(large_row["line"]["refusal_reason"], "NOT_SOLD_ALONE");
    assert_eq!(
        large_row["options"][0]["line"]["refusal_reason"],
        "NOT_OFFERED"
    );
    assert!(large_row["options"][0].get("price").is_none());

    // A draft is checked as its write would check it.
    let refused = preview(serde_json::json!({
        "draft_modifier_group": size_draft(serde_json::json!(
            { "menu_item_id": large, "price_mode": "OPTION_PRICE_MODE_FIXED" }
        )),
    }))
    .await
    .expect("route the preview");
    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // A delivery rule as typed: dine-in + 10 %, to 1,000. The store rates only dine-in, so the line
    // names why it cannot be sold, beside the price the rule gives.
    let ruled = json_body(
        preview(serde_json::json!({
            "sales_channel": "SALES_CHANNEL_DELIVERY",
            "draft_price_rule": {
                "sales_channel": "SALES_CHANNEL_DELIVERY",
                "rule": {
                    "tenant_id": tenant, "base_sales_channel": "SALES_CHANNEL_DINE_IN",
                    "adjust_mode": "PRICE_ADJUST_MODE_PLUS_PERCENT", "bps": 1_000,
                    "rounding_step": 1_000,
                },
            },
        }))
        .await
        .expect("route the preview"),
    )
    .await;
    assert_eq!(ruled["sales_channel"], "SALES_CHANNEL_DELIVERY");
    assert_eq!(minor(&ruled["items"][0]["base_unit_price"]), Some(165_000));
    assert_eq!(
        ruled["items"][0]["line"]["refusal_reason"],
        "TAX_RATE_NOT_CONFIGURED"
    );
    assert_eq!(ruled["items"][0]["options"], serde_json::json!([]));

    // No items, or more than 200, is refused before anything is read.
    let none = preview(serde_json::json!({ "menu_item_ids": [] }))
        .await
        .expect("route the preview");
    assert_eq!(none.status(), StatusCode::BAD_REQUEST);
    let many: Vec<String> = (0..201).map(ulid_text).collect();
    let too_many = preview(serde_json::json!({ "menu_item_ids": many }))
        .await
        .expect("route the preview");
    assert_eq!(too_many.status(), StatusCode::BAD_REQUEST);

    // Nothing was stored: the saved group still prices Large at 50,000, and no rule exists.
    let saved = json_body(
        router
            .clone()
            .oneshot(post_with_cookie(
                "/admin/catalog/quote",
                &serde_json::json!({
                    "tenant_id": tenant, "store_id": store, "menu_id": menu_id,
                    "menu_item_id": pizza, "modifier_choices": [{ "menu_item_id": large }],
                }),
                &cookie,
            ))
            .await
            .expect("route the quote"),
    )
    .await;
    assert_eq!(minor(&saved["unit_price"]), Some(200_000));
    let stored_rules = json_body(
        router
            .clone()
            .oneshot(get_with_cookie(
                &format!("/admin/catalog/menus/{menu_id}/price-rules?tenant_id={tenant}"),
                &cookie,
            ))
            .await
            .expect("route the rules"),
    )
    .await;
    assert_eq!(stored_rules, serde_json::json!([]));
}
