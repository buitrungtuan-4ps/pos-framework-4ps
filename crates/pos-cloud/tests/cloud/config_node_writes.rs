// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A whole layer and a rollback are held to each node's own permission (ADR-0344 decisions 3 to 6).

use axum::http::StatusCode;
use pos_cloud::auth::admin::AdminRole;
use pos_cloud::config_tree::{CapabilityValidator, ConfigLevel, ConfigTree, ConfigTreeStore};
use pos_proto::ids::{ConfigVersionId, StoreId};
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    FakeConfigTrees, admin_cookie, get_with_cookie, json_body, post_config_with_etag,
    put_with_etag, role_session_cookie, settings_stores, tenant,
};

fn version(n: u128) -> ConfigVersionId {
    ConfigVersionId::new(Ulid::from_u128(n))
}

/// What the store ran first, and what it runs now: a person has left, a device was retired and a
/// switch changed. Demo data only.
fn documents() -> (Value, Value) {
    let staff = |id: &str| json!({ "staff": [{ "id": id, "name": "Demo", "code": "9", "pin_phc": "hash" }] });
    (
        json!({ "tips_enabled": true, "campaigns": { "campaigns": [] }, "permissions": staff("01LEFT") }),
        json!({ "tips_enabled": false, "campaigns": { "campaigns": [] }, "permissions": staff("01STAYS"),
                "revoked_devices": { "device_ids": ["01J00000000000000000000DEV"] } }),
    )
}

async fn a_store_with_history(trees: &FakeConfigTrees, store: StoreId) {
    let (first, now) = documents();
    let mut tree = ConfigTree::new(store, CapabilityValidator);
    for (n, document) in [(1, first), (2, now)] {
        tree.publish(ConfigLevel::Store, document, version(n), Vec::new())
            .expect("a coherent document");
    }
    trees
        .save(tenant(), store, &tree.state(), None)
        .await
        .expect("save the tree");
}

fn uri(store: StoreId, path: &str) -> String {
    format!(
        "/admin/stores/{}/config{path}?tenant_id={}",
        store.as_ulid(),
        tenant().as_ulid()
    )
}

#[tokio::test]
async fn a_layer_write_is_refused_at_the_first_node_out_of_the_roles_reach() {
    let (router, trees, admin) = crate::settings_print_bindings::settings_app_with_admin();
    let owner = admin_cookie(&router).await;
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let [store, ..] = settings_stores();
    a_store_with_history(&trees, store).await;
    let write = |layer: Value, cookie: String| {
        let router = router.clone();
        async move {
            let current = version(2).to_string();
            let request = put_with_etag(&uri(store, "/store"), &layer, &cookie, &current);
            router.oneshot(request).await.expect("route the write")
        }
    };

    // What Ops is shown: no prices, no names.
    let shown = json!({ "tips_enabled": false,
        "permissions": { "staff": [{ "id": "01STAYS" }] },
        "revoked_devices": { "device_ids": ["01J00000000000000000000DEV"] } });
    let with = |key: &str, value: Value| {
        let mut layer = shown.clone();
        layer[key] = value;
        layer
    };

    let refused = write(
        with("campaigns", json!({ "campaigns": [], "note": 1 })),
        ops.clone(),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let error = json_body(refused).await["error"].take();
    assert_eq!(error["missing_permission"], "console.campaigns.manage");
    assert_eq!(error["details"][0]["field"], "campaigns");

    for cookie in [&ops, &owner] {
        let mut typed = with("permissions", json!({ "staff": [] }));
        // The owner is shown the campaigns, so leaving them out would be a write of its own.
        if cookie == &owner {
            typed["campaigns"] = json!({ "campaigns": [] });
        }
        let refused = write(typed, cookie.clone()).await;
        assert_eq!(
            refused.status(),
            StatusCode::BAD_REQUEST,
            "nobody types this node"
        );
        let error = json_body(refused).await["error"].take();
        assert_eq!(error["details"][0]["reason"], "COMPILED_NODE");
    }

    // Its own switch it may set, and what it was not shown is still there.
    let written = write(with("tips_enabled", json!(true)), ops).await;
    assert_eq!(written.status(), StatusCode::OK);
    let read = router
        .oneshot(get_with_cookie(&uri(store, ""), &owner))
        .await
        .expect("route the read");
    let now = json_body(read).await;
    assert_eq!(now["tips_enabled"], true);
    assert_eq!(now["campaigns"], json!({ "campaigns": [] }));
    assert_eq!(now["permissions"]["staff"][0]["name"], "Demo");
}

#[tokio::test]
async fn a_rollback_brings_back_choices_and_not_people_or_retired_devices() {
    let (router, trees, admin) = crate::settings_print_bindings::settings_app_with_admin();
    let owner = admin_cookie(&router).await;
    let ops = role_session_cookie(&admin, AdminRole::Ops, "ops-token").await;
    let [store, ..] = settings_stores();
    a_store_with_history(&trees, store).await;

    let rolled = router
        .clone()
        .oneshot(post_config_with_etag(
            &uri(store, "/rollback"),
            &json!({ "version_id": version(1).to_string() }),
            &ops,
            &version(2).to_string(),
        ))
        .await
        .expect("route the rollback");
    assert_eq!(rolled.status(), StatusCode::OK);
    assert_eq!(
        json_body(rolled).await["kept_nodes"],
        json!(["permissions", "revoked_devices"])
    );

    let read = router
        .oneshot(get_with_cookie(&uri(store, ""), &owner))
        .await
        .expect("route the read");
    let now = json_body(read).await;
    assert_eq!(now["tips_enabled"], true, "the choice came back");
    assert_eq!(now["permissions"]["staff"][0]["id"], "01STAYS");
    assert_eq!(
        now["revoked_devices"]["device_ids"][0],
        "01J00000000000000000000DEV"
    );
}

/// ADR-0344, amendment 1: across a symbol change, a rollback brings back when an invoice is issued, and
/// neither the symbol the store left nor the erasure of invoice buyers it once allowed. The answer names
/// what stayed, field by field.
#[tokio::test]
async fn a_rollback_across_a_symbol_change_keeps_the_symbol_and_the_refused_erasure() {
    let (router, trees, _admin) = crate::settings_print_bindings::settings_app_with_admin();
    let owner = admin_cookie(&router).await;
    let [store, ..] = settings_stores();
    let mut tree = ConfigTree::new(store, CapabilityValidator);
    for (n, moment, symbol, erasure) in [
        (1, "AT_SETTLE", "1C26MAA", "BUYER_ERASURE_ALLOWED"),
        (2, "BATCH_WINDOW", "1C26MAB", "BUYER_ERASURE_REFUSED"),
    ] {
        let document = json!({ "einvoice": {
            "issue_moment": format!("E_INVOICE_ISSUE_MOMENT_{moment}"),
            "symbol": symbol,
            "buyer_erasure": erasure,
        } });
        tree.publish(ConfigLevel::Store, document, version(n), Vec::new())
            .expect("a coherent document");
    }
    trees
        .save(tenant(), store, &tree.state(), None)
        .await
        .expect("save the tree");

    let rolled = router
        .clone()
        .oneshot(post_config_with_etag(
            &uri(store, "/rollback"),
            &json!({ "version_id": version(1).to_string() }),
            &owner,
            &version(2).to_string(),
        ))
        .await
        .expect("route the rollback");
    assert_eq!(rolled.status(), StatusCode::OK);
    let answer = json_body(rolled).await;

    let read = router
        .oneshot(get_with_cookie(&uri(store, ""), &owner))
        .await
        .expect("route the read");
    assert_eq!(
        json_body(read).await["einvoice"],
        json!({
            "issue_moment": "E_INVOICE_ISSUE_MOMENT_AT_SETTLE",
            "symbol": "1C26MAB",
            "buyer_erasure": "BUYER_ERASURE_REFUSED",
        })
    );
    assert_eq!(
        answer["kept_nodes"],
        json!(["einvoice.buyer_erasure", "einvoice.symbol"])
    );
}
