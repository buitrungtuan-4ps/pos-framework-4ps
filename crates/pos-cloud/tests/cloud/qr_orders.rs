// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A guest's QR order (ADR-0057), and the one switch that turns QR ordering on (ADR-0160 decision 5).

use std::sync::Arc;

use axum::http::StatusCode;
use http_body_util::BodyExt as _;
use pos_cloud::audit::NoopAuditRecorder;
use pos_cloud::http;
use pos_cloud::qr::{TableTokenSecret, mint_table_token};
use pos_cloud::qr_http::qr_router;
use pos_fakes::FakeIntake;
use pos_fakes::vendors::known_menu_item;
use pos_proto::ids::{MenuItemId, TableId};
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::{
    EmptyConfigTrees, FakeAdmin, FakeConfigTrees, FakePeople, NOW_MS, admin_cookie, clock,
    config_capabilities_app, json_body, order_store, people_preview_app, post_json,
    post_with_cookie, provisioned_admin, put_with_cookie, seed_versions, store_id, tenant,
};

/// The table a QR test signs a token for, in `order_store()`.
pub(crate) fn qr_table() -> TableId {
    TableId::new(Ulid::from_u128(0x7AB1E))
}

/// A guest QR body: no store/table/channel on the wire (they ride the token), just the reference,
/// the lines, and when it was placed.
pub(crate) fn qr_body(token: &str, reference: &str, menu_item: MenuItemId) -> serde_json::Value {
    serde_json::json!({
        "table_token": token,
        "external_reference": reference,
        "lines": [{ "menu_item_id": menu_item.to_string(), "quantity_milli": 1000 }],
        "placed_at_ms": NOW_MS,
    })
}

#[tokio::test]
async fn a_signed_qr_order_is_accepted_and_awaits_staff_confirmation() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let (known, _price) = known_menu_item();
    // A store that has turned QR ordering on, which is all it publishes (ADR-0160 decision 5).
    let trees = FakeConfigTrees::default();
    seed_versions(
        &trees,
        tenant(),
        order_store(),
        &[(NOW_MS, serde_json::json!({ "qr_ordering_enabled": true }))],
    );
    let router = qr_router(secret, FakeIntake::new(), trees, clock());
    let response = router
        .oneshot(post_json("/v1/qr/orders", &qr_body(&token, "qr-1", known)))
        .await
        .expect("route the QR order");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["created"].as_bool(), Some(true));
    assert_eq!(
        value["awaiting_staff_confirmation"].as_bool(),
        Some(true),
        "a QR order (a table order) waits for staff by default (ADR-0057)"
    );
}

/// The intake is idempotent on a reference within the store and channel, so a guest who sends
/// another table's reference gets an order of their own, never the other table's order back (phase 9
/// security review, finding G4).
#[tokio::test]
async fn one_reference_from_two_tables_is_two_orders() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let other_table = TableId::new(Ulid::from_u128(0x0E));
    let (known, _price) = known_menu_item();
    let trees = FakeConfigTrees::default();
    seed_versions(
        &trees,
        tenant(),
        order_store(),
        &[(NOW_MS, serde_json::json!({ "qr_ordering_enabled": true }))],
    );
    let router = qr_router(secret.clone(), FakeIntake::new(), trees, clock());
    for table in [qr_table(), other_table] {
        let token = mint_table_token(&secret, tenant(), order_store(), table);
        let response = router
            .clone()
            .oneshot(post_json(
                "/v1/qr/orders",
                &qr_body(&token, "qr-same", known),
            ))
            .await
            .expect("route the QR order");
        assert_eq!(response.status(), StatusCode::CREATED);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["created"].as_bool(), Some(true), "{table}");
    }
}

#[tokio::test]
async fn an_unsigned_qr_token_is_forbidden_and_never_reaches_intake() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    // A token minted with a different secret does not verify against ours.
    let forged = mint_table_token(
        &TableTokenSecret::new("someone-elses-secret"),
        tenant(),
        order_store(),
        qr_table(),
    );
    let (known, _price) = known_menu_item();
    let router = qr_router(secret, FakeIntake::new(), EmptyConfigTrees, clock());
    let response = router
        .oneshot(post_json("/v1/qr/orders", &qr_body(&forged, "qr-x", known)))
        .await
        .expect("route the forged QR order");
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "an untrusted table token is refused before intake"
    );
}

/// A guest's order is refused until the store's published configuration turns the switch on.
/// `qr.enabled`, which the intake read before, decides nothing now: a store that publishes it alone
/// has not turned QR ordering on.
#[tokio::test]
async fn a_guest_qr_order_is_refused_until_the_store_turns_its_switch_on() {
    let secret = TableTokenSecret::new("qr-endpoint-secret");
    let token = mint_table_token(&secret, tenant(), order_store(), qr_table());
    let (known, _price) = known_menu_item();

    let refused = |router: axum::Router, reference: &'static str| {
        let body = qr_body(&token, reference, known);
        async move {
            let response = router
                .oneshot(post_json("/v1/qr/orders", &body))
                .await
                .expect("route the QR order");
            (response.status(), json_body(response).await)
        }
    };

    // Nothing published: the switch's default, which is off.
    let (status, body) = refused(
        qr_router(secret.clone(), FakeIntake::new(), EmptyConfigTrees, clock()),
        "qr-none",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(
        body["error"]["message"], "QR ordering is not enabled for this store",
        "{body}"
    );

    for (reference, document) in [
        (
            "qr-node-only",
            serde_json::json!({ "qr": { "enabled": true } }),
        ),
        (
            "qr-switched-off",
            serde_json::json!({ "qr_ordering_enabled": false }),
        ),
    ] {
        let trees = FakeConfigTrees::default();
        seed_versions(
            &trees,
            tenant(),
            order_store(),
            &[(NOW_MS, document.clone())],
        );
        let (status, body) = refused(
            qr_router(secret.clone(), FakeIntake::new(), trees, clock()),
            reference,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{document}: {body}");
    }
}

/// The capability and channel publishes over one tree, so a test can turn the switch and see what
/// follows it.
pub(crate) fn qr_switch_app(admin: FakeAdmin, trees: FakeConfigTrees) -> axum::Router {
    config_capabilities_app(admin.clone(), trees.clone()).merge(http::config_channels_router(
        trees,
        http::DraftNodes::new(Arc::new(
            pos_cloud_config::config_drafts::InMemoryConfigDrafts::new(),
        )),
        admin,
        clock(),
        Arc::new(NoopAuditRecorder),
    ))
}

/// The Store layer of [`store_id`]'s tree, as the last publish left it.
pub(crate) fn qr_store_layer(trees: &FakeConfigTrees) -> serde_json::Value {
    trees
        .rows
        .lock()
        .expect("lock")
        .get(&(tenant(), store_id()))
        .map_or(serde_json::Value::Null, |row| row.record.layers[2].clone())
}

/// Publishes one body to one route as the console would, and expects it accepted.
pub(crate) async fn publish_ok(
    router: &axum::Router,
    cookie: &str,
    uri: &str,
    mut body: serde_json::Value,
) {
    if let serde_json::Value::Object(map) = &mut body {
        map.insert(
            "tenant_id".to_owned(),
            serde_json::json!(tenant().as_ulid().to_string()),
        );
        map.insert(
            "store_id".to_owned(),
            serde_json::json!(store_id().as_ulid().to_string()),
        );
    }
    let response = router
        .clone()
        .oneshot(put_with_cookie(uri, &body, cookie))
        .await
        .expect("route the publish");
    let status = response.status();
    assert_eq!(
        status,
        StatusCode::OK,
        "{uri}: {}",
        json_body(response).await
    );
}

/// Turning the switch publishes `qr.enabled` and the QR channel with it, so an edge on an earlier
/// release, which reads only the channel list, and anything still reading `qr.enabled` agree.
#[tokio::test]
async fn turning_the_qr_switch_on_and_off_carries_qr_enabled_and_the_qr_channel_with_it() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    let router = qr_switch_app(admin, trees.clone());
    let cookie = admin_cookie(&router).await;

    // A list without the switch: the switch is off, so the list keeps QR out and `qr.enabled`,
    // which would read as on while absent, is written off.
    publish_ok(
        &router,
        &cookie,
        "/admin/config/channels",
        serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"] }),
    )
    .await;
    let layer = qr_store_layer(&trees);
    assert_eq!(
        layer["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_DINE_IN"])
    );
    assert_eq!(layer["qr"], serde_json::json!({ "enabled": false }));
    assert!(
        layer.get("qr_ordering_enabled").is_none(),
        "the switch was not written"
    );

    publish_ok(
        &router,
        &cookie,
        "/admin/config/capabilities",
        serde_json::json!({ "flags": { "qr_ordering_enabled": true } }),
    )
    .await;
    let layer = qr_store_layer(&trees);
    assert_eq!(layer["qr_ordering_enabled"], true);
    assert_eq!(layer["qr"]["enabled"], true);
    assert_eq!(
        layer["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"]),
        "the QR channel joins the store's own list"
    );

    publish_ok(
        &router,
        &cookie,
        "/admin/config/capabilities",
        serde_json::json!({ "flags": { "qr_ordering_enabled": false } }),
    )
    .await;
    let layer = qr_store_layer(&trees);
    assert_eq!(layer["qr_ordering_enabled"], false);
    assert_eq!(layer["qr"]["enabled"], false);
    assert_eq!(
        layer["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_DINE_IN"])
    );
}

/// A `qr` publish without `enabled` takes the store's switch, and one with it — an older console's
/// checkbox, or a cohort copy — sets the switch, with what follows it.
#[tokio::test]
async fn a_qr_publish_takes_the_switch_and_one_naming_enabled_sets_it() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    let router = qr_switch_app(admin, trees.clone());
    let cookie = admin_cookie(&router).await;
    let guardrails = serde_json::json!({
        "staff_confirmation_required": false,
        "per_table_limit": 5,
        "rate_window_secs": 60,
    });

    publish_ok(
        &router,
        &cookie,
        "/admin/config/channels",
        serde_json::json!({ "enabled": ["SALES_CHANNEL_TAKEAWAY"] }),
    )
    .await;
    publish_ok(&router, &cookie, "/admin/config/qr", guardrails.clone()).await;
    let layer = qr_store_layer(&trees);
    assert_eq!(
        layer["qr"],
        serde_json::json!({
            "staff_confirmation_required": false,
            "per_table_limit": 5,
            "rate_window_secs": 60,
            "enabled": false,
        }),
        "the guardrails, and `enabled` following the switch, which is off"
    );
    assert!(layer.get("qr_ordering_enabled").is_none());

    let mut named = guardrails;
    if let serde_json::Value::Object(map) = &mut named {
        map.insert("enabled".to_owned(), serde_json::json!(true));
    }
    publish_ok(&router, &cookie, "/admin/config/qr", named).await;
    let layer = qr_store_layer(&trees);
    assert_eq!(
        layer["qr_ordering_enabled"], true,
        "`enabled` is the switch"
    );
    assert_eq!(layer["qr"]["enabled"], true);
    assert_eq!(
        layer["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_TAKEAWAY", "SALES_CHANNEL_QR"])
    );
}

/// A channel list the console publishes has its QR channel set by the switch, and keeps what a
/// list means: an empty list takes no channel and stays empty, and a list of QR alone keeps it.
#[tokio::test]
async fn a_published_channel_list_follows_the_switch_and_keeps_what_a_list_means() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    let router = qr_switch_app(admin, trees.clone());
    let cookie = admin_cookie(&router).await;
    let list = |trees: &FakeConfigTrees| qr_store_layer(trees)["channels"]["enabled"].clone();

    publish_ok(
        &router,
        &cookie,
        "/admin/config/capabilities",
        serde_json::json!({ "flags": { "qr_ordering_enabled": true } }),
    )
    .await;
    publish_ok(
        &router,
        &cookie,
        "/admin/config/channels",
        serde_json::json!({ "enabled": ["SALES_CHANNEL_DELIVERY"] }),
    )
    .await;
    assert_eq!(
        list(&trees),
        serde_json::json!(["SALES_CHANNEL_DELIVERY", "SALES_CHANNEL_QR"]),
        "the switch is on, so the list carries QR"
    );

    publish_ok(
        &router,
        &cookie,
        "/admin/config/channels",
        serde_json::json!({ "enabled": [] }),
    )
    .await;
    assert_eq!(
        list(&trees),
        serde_json::json!([]),
        "an empty list takes no channel"
    );

    publish_ok(
        &router,
        &cookie,
        "/admin/config/capabilities",
        serde_json::json!({ "flags": { "qr_ordering_enabled": false } }),
    )
    .await;
    assert_eq!(list(&trees), serde_json::json!([]), "and stays empty");

    publish_ok(
        &router,
        &cookie,
        "/admin/config/channels",
        serde_json::json!({ "enabled": ["SALES_CHANNEL_QR"] }),
    )
    .await;
    assert_eq!(
        list(&trees),
        serde_json::json!(["SALES_CHANNEL_QR"]),
        "taking QR out of a list of QR alone would empty it and refuse every order"
    );
}

/// The preview of a switch publish shows what follows the switch, as the publish would write it.
#[tokio::test]
async fn a_preview_of_the_qr_switch_shows_what_follows_it() {
    let admin = provisioned_admin();
    let trees = FakeConfigTrees::default();
    seed_versions(
        &trees,
        tenant(),
        store_id(),
        &[(
            NOW_MS,
            serde_json::json!({
                "qr_ordering_enabled": true,
                "channels": { "enabled": ["SALES_CHANNEL_DINE_IN", "SALES_CHANNEL_QR"] },
            }),
        )],
    );
    let router = people_preview_app(admin, FakePeople::default(), trees);
    let cookie = admin_cookie(&router).await;
    let previewed = router
        .oneshot(post_with_cookie(
            "/admin/config/preview",
            &serde_json::json!({
                "tenant_id": tenant().as_ulid().to_string(),
                "store_id": store_id().as_ulid().to_string(),
                "node": "capabilities",
                "arguments": { "flags": { "qr_ordering_enabled": false } },
            }),
            &cookie,
        ))
        .await
        .expect("route the preview");
    assert_eq!(previewed.status(), StatusCode::OK);
    let preview = json_body(previewed).await;
    assert_eq!(
        preview["diff"],
        serde_json::json!({
            "qr_ordering_enabled": false,
            "qr": { "enabled": false },
            "channels": { "enabled": ["SALES_CHANNEL_DINE_IN"] },
        }),
        "{preview}"
    );
}
