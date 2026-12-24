// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `receipt.print_bindings` through `PUT /admin/settings`
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 3): a sound value reaches every store on its `receipt` node, and each refusal names its
//! reason. The named templates are not written around their own permission through a store's
//! authored layer (ADR-0294 decision 3). Fake identifiers only.

use axum::http::StatusCode;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::config_tree::ConfigTreeStore;
use tower::ServiceExt;

use serde_json::{Value, json};

use crate::{
    FakeAdmin, FakeConfigTrees, admin_cookie, json_body, put_number, put_with_cookie,
    put_with_etag, role_session_cookie, settings_app, settings_app_with_packages, settings_stores,
    tenant, tenant_layer_node,
};

const KEY: &str = "receipt.print_bindings";
const TEMPLATES: &str = "receipt.document_templates";
const TICKET: &str = "PRINT_DOCUMENT_KIND_KITCHEN_TICKET";

/// The settings app with its admin store, so a test can sign in a person of any role.
pub(crate) fn settings_app_with_admin() -> (axum::Router, FakeConfigTrees, FakeAdmin) {
    let (router, config_trees, _, admin) = settings_app_with_packages(
        std::sync::Arc::new(pos_cloud::audit::NoopAuditRecorder),
        pos_cloud_config::packages::InMemoryPackages::new(),
        pos_cloud_config::package_pin::InMemoryReleases::new(),
    );
    (router, config_trees, admin)
}

/// Writes `value` at the tenant, and answers the status and the body.
async fn write(router: &axum::Router, cookie: &str, value: &Value) -> (StatusCode, Value) {
    write_to(router, cookie, KEY, value).await
}

/// Writes `value` to `key` at the tenant, and answers the status and the body.
async fn write_to(
    router: &axum::Router,
    cookie: &str,
    key: &str,
    value: &Value,
) -> (StatusCode, Value) {
    let answer = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &put_number(key, value),
            cookie,
        ))
        .await
        .expect("route the write");
    let status = answer.status();
    (status, json_body(answer).await)
}

#[tokio::test]
async fn copies_reach_every_store_on_its_receipt_node() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let bindings = json!([
        {
            "binding_id": "tickets_twice",
            "when": "sales.order_line.fired",
            "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
            "target": "PRINT_TARGET_LINE_STATION",
            "copies": 2
        },
        {
            "binding_id": "bill_check_twice",
            "when": "billing.check.printed",
            "document_kind": "PRINT_DOCUMENT_KIND_PRE_BILL",
            "target": "PRINT_TARGET_TILL",
            "copies": 2,
            "channels": ["SALES_CHANNEL_DINE_IN"]
        }
    ]);
    let (status, body) = write(&router, &cookie, &bindings).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for store_id in settings_stores() {
        assert_eq!(
            tenant_layer_node(&config_trees, store_id, "receipt").await,
            Some(json!({ "print_bindings": bindings })),
            "the node the edge reads"
        );
    }
}

#[tokio::test]
async fn each_refusal_names_its_reason_and_writes_nothing() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let cases = [
        (
            json!([{ "binding_id": "receipt_in_kitchen", "when": "billing.bill.settled",
                     "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
                     "target": "PRINT_TARGET_LINE_STATION", "copies": 1 }]),
            "PRINT_TARGET_NOT_ALLOWED",
        ),
        (
            json!([{ "binding_id": "no_receipt", "when": "billing.bill.settled",
                     "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
                     "target": "PRINT_TARGET_TILL", "copies": 0 }]),
            "SWITCHED_BY_ANOTHER_SETTING",
        ),
        (
            json!([{ "binding_id": "named", "when": "billing.check.printed",
                     "document_kind": "PRINT_DOCUMENT_KIND_PRE_BILL",
                     "template_id": "bill_big",
                     "target": "PRINT_TARGET_TILL", "copies": 1 }]),
            "PRINT_TEMPLATE_NOT_AVAILABLE",
        ),
        (
            json!([{ "binding_id": "too_many", "when": "sales.order_line.fired",
                     "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                     "target": "PRINT_TARGET_LINE_STATION", "copies": 6 }]),
            "OUT_OF_RANGE",
        ),
        (json!({ "not": "a list" }), "INVALID_VALUE"),
    ];
    for (value, reason) in cases {
        let (status, body) = write(&router, &cookie, &value).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert!(body.to_string().contains(reason), "{reason}: {body}");
    }
    let [first, _, _] = settings_stores();
    assert_eq!(
        tenant_layer_node(&config_trees, first, "receipt").await,
        None
    );
}

#[tokio::test]
async fn a_named_station_is_written_at_its_store_and_must_be_the_stores() {
    let (router, _, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let at_station = json!([{ "binding_id": "tickets_at_oven", "when": "sales.order_line.fired",
                              "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                              "target": "PRINT_TARGET_STATION",
                              "station_id": "01J0000000000000000000ST01", "copies": 1 }]);
    let (status, body) = write(&router, &cookie, &at_station).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body.to_string().contains("PRINT_TARGET_NEEDS_STORE_SCOPE"),
        "{body}"
    );

    let [first, _, _] = settings_stores();
    let mut at_store = put_number(KEY, &at_station);
    at_store["scope"] = json!("SETTING_SCOPE_STORE");
    at_store["scope_id"] = json!(first.as_ulid().to_string());
    let answer = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &at_store, &cookie))
        .await
        .expect("route the write");
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    let body = json_body(answer).await;
    assert!(body.to_string().contains("PRINT_TARGET_UNKNOWN"), "{body}");
}

/// ADR-0294 decision 3: a store's authored layer is no way around a setting's own permission. Ops
/// holds `console.config.publish` but not `console.print_templates.manage`, so a layer carrying
/// named templates is refused by name and stores nothing, while a layer that leaves them alone is
/// published.
#[tokio::test]
async fn an_authored_layer_cannot_write_named_templates_without_their_permission() {
    let (router, config_trees, admin) = settings_app_with_admin();
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let [store_id, _, _] = settings_stores();
    let uri = format!(
        "/admin/stores/{}/config/store?tenant_id={}",
        store_id.as_ulid(),
        tenant().as_ulid()
    );
    let layer = json!({ "receipt": { "document_templates": [{
        "template_id": "kitchen_big",
        "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
        "footer_keys": ["receipt.footer.thanks"]
    }] } });
    let answer = router
        .clone()
        .oneshot(put_with_etag(&uri, &layer, &ops, "*"))
        .await
        .expect("route the layer");
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let body = json_body(answer).await;
    assert_eq!(body["error"]["status"], "PERMISSION_DENIED", "{body}");
    assert_eq!(
        body["error"]["missing_permission"], "console.print_templates.manage",
        "{body}"
    );
    assert!(
        config_trees
            .load(tenant(), store_id)
            .await
            .expect("load")
            .is_none(),
        "nothing is stored"
    );

    let answer = router
        .oneshot(put_with_etag(&uri, &json!({}), &ops, "*"))
        .await
        .expect("route the layer");
    assert_eq!(
        answer.status(),
        StatusCode::OK,
        "a layer without them is Ops' to write"
    );
}

/// ADR-0297 decision 2: a kitchen ticket's named template, with keys the grid has, reaches every
/// store, and a binding of a kitchen ticket may name it once it does; a key the grid has no English
/// for, a kind this release prints no template on, and a template no store holds are refused by
/// name.
#[tokio::test]
async fn a_named_kitchen_template_reaches_every_store_and_a_binding_may_name_it() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let named = |key: &str, kind: &str| json!([{ "template_id": "kitchen_big", "document_kind": kind, "footer_keys": [key] }]);
    for (value, reason) in [
        (
            named("receipt.footer.untranslated", TICKET),
            "UNKNOWN_TRANSLATION_KEY",
        ),
        (
            named("receipt.footer.thanks", "PRINT_DOCUMENT_KIND_RECEIPT"),
            "PRINT_TEMPLATE_NOT_AVAILABLE",
        ),
    ] {
        let (status, body) = write_to(&router, &cookie, TEMPLATES, &value).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert!(body.to_string().contains(reason), "{reason}: {body}");
    }
    let bindings = json!([{ "binding_id": "big_tickets", "when": "sales.order_line.fired",
                            "document_kind": TICKET, "template_id": "kitchen_big",
                            "target": "PRINT_TARGET_LINE_STATION", "copies": 1 }]);
    // Before the template exists, a binding cannot name it.
    let (status, body) = write(&router, &cookie, &bindings).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body.to_string().contains("PRINT_TEMPLATE_UNKNOWN"),
        "{body}"
    );
    let templates = named("receipt.footer.thanks", TICKET);
    let (status, body) = write_to(&router, &cookie, TEMPLATES, &templates).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = write(&router, &cookie, &bindings).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for store_id in settings_stores() {
        assert_eq!(
            tenant_layer_node(&config_trees, store_id, "receipt").await,
            Some(json!({ "document_templates": templates, "print_bindings": bindings })),
            "the node the edge reads"
        );
    }
}

/// A store's authored layer is held to the register for each setting it adds or changes, as
/// `PUT /admin/settings` holds a value: a named template on a kind this release prints none on, and
/// a binding of no known shape, are refused with the settings route's reason and store nothing, so
/// the edge is never sent a `receipt` node it would refuse to read.
#[tokio::test]
async fn an_authored_layer_is_held_to_the_register_as_the_settings_route_is() {
    let (router, config_trees, admin) = settings_app_with_admin();
    let owner = role_session_cookie(&admin, AdminRole::Admin, "admin-token").await;
    let [store_id, _, _] = settings_stores();
    let uri = format!(
        "/admin/stores/{}/config/store?tenant_id={}",
        store_id.as_ulid(),
        tenant().as_ulid()
    );
    let receipt_kind = json!({ "receipt": { "document_templates": [{
        "template_id": "receipt_big",
        "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
        "footer_keys": ["receipt.footer.thanks"]
    }] } });
    let not_a_binding = json!({ "receipt": { "print_bindings": [{ "binding_id": "Not An Id" }] } });
    for (layer, reason) in [
        (&receipt_kind, "PRINT_TEMPLATE_NOT_AVAILABLE"),
        (&not_a_binding, "INVALID_VALUE"),
    ] {
        let answer = router
            .clone()
            .oneshot(put_with_etag(&uri, layer, &owner, "*"))
            .await
            .expect("route the layer");
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{layer}");
        let body = json_body(answer).await;
        assert!(body.to_string().contains(reason), "{reason}: {body}");
    }
    assert!(
        config_trees
            .load(tenant(), store_id)
            .await
            .expect("load")
            .is_none(),
        "nothing is stored"
    );

    let kitchen = json!({ "receipt": { "document_templates": [{
        "template_id": "kitchen_big",
        "document_kind": TICKET,
        "footer_keys": ["receipt.footer.thanks"]
    }] } });
    let answer = router
        .oneshot(put_with_etag(&uri, &kitchen, &owner, "*"))
        .await
        .expect("route the layer");
    assert_eq!(
        answer.status(),
        StatusCode::OK,
        "a sound layer is published"
    );
}
