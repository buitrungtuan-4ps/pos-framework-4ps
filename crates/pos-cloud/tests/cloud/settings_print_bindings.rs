// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `receipt.print_bindings` through `PUT /admin/settings`
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 3): a sound value reaches every store on its `receipt` node, and each refusal names its
//! reason. Fake identifiers only.

use axum::http::StatusCode;
use tower::ServiceExt;

use serde_json::{Value, json};

use crate::{
    admin_cookie, json_body, put_number, put_with_cookie, settings_app, settings_stores,
    tenant_layer_node,
};

const KEY: &str = "receipt.print_bindings";

/// Writes `value` at the tenant, and answers the status and the body.
async fn write(router: &axum::Router, cookie: &str, value: &Value) -> (StatusCode, Value) {
    let answer = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &put_number(KEY, value),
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
            json!([{ "binding_id": "named", "when": "sales.order_line.fired",
                     "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                     "template_id": "kitchen_big",
                     "target": "PRINT_TARGET_LINE_STATION", "copies": 1 }]),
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
