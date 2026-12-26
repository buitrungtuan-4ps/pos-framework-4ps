// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store's form-driven nodes save a draft with `publish: false`, which is previewed, listed,
//! discarded or published, and goes stale when the node is published by another way (ADR-0331).

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::AuditSink;
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::{Cloud, http};
use pos_cloud_config::config_drafts::InMemoryConfigDrafts;
use pos_fakes::FakeStore;
use tower::ServiceExt;

use crate::fake_floor::FakeFloor;
use crate::{
    FakeAudit, FakeCampaigns, FakeCatalog, FakeConfigTrees, FakeInventory, FakeKeys, FakePeople,
    FakeReasonCodes, FakeRegistry, FakeRollups, FakeTaxRates, FakeWebhooks, admin_cookie, app_all,
    clock, delete_with_cookie, get_with_cookie, json_body, post_with_cookie, provisioned_admin,
    put_with_cookie, settings_compile_over, store_id, tenant,
};

/// The node routes, the draft routes and the preview over one tree, one draft store and one trail.
fn drafts_app(trees: &FakeConfigTrees, audit: &FakeAudit) -> axum::Router {
    let admin = provisioned_admin();
    let drafts = http::DraftNodes::new(Arc::new(InMemoryConfigDrafts::new()));
    let recorder = Arc::new(AuditSink::new(audit.clone()));
    http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::config_channels_router(
        trees.clone(),
        drafts.clone(),
        admin.clone(),
        clock(),
        recorder.clone(),
    ))
    .merge(http::config_drafts_router(
        trees.clone(),
        drafts.clone(),
        admin.clone(),
        clock(),
        recorder,
    ))
    .merge(http::config_preview_router(
        trees.clone(),
        http::batch_nodes(
            (
                FakeCatalog::default(),
                pos_cloud_config::package_pin::InMemoryReleases::new(),
            ),
            FakeTaxRates::default(),
            FakeCampaigns,
            FakeInventory::default(),
            FakeReasonCodes::default(),
            (FakePeople::default(), trees.clone()),
            FakeFloor::default(),
            InMemoryFeeRules::new(),
            FakeRegistry::default(),
        ),
        settings_compile_over(FakeRegistry::default(), trees.clone(), admin.clone()),
        drafts,
        admin,
        clock(),
    ))
}

fn pair() -> serde_json::Value {
    serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id().as_ulid().to_string(),
    })
}

fn with(mut body: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    if let (Some(fields), serde_json::Value::Object(more)) = (body.as_object_mut(), extra) {
        fields.extend(more);
    }
    body
}

fn drafts_uri() -> String {
    format!(
        "/admin/config/drafts?tenant_id={}&store_id={}",
        tenant().as_ulid(),
        store_id().as_ulid()
    )
}

async fn store_layer(trees: &FakeConfigTrees) -> serde_json::Value {
    trees
        .load(tenant(), store_id())
        .await
        .expect("load")
        .map_or(serde_json::Value::Null, |tree| {
            tree.record.layers[2].clone()
        })
}

async fn send(
    router: &axum::Router,
    request: axum::http::Request<axum::body::Body>,
) -> (StatusCode, serde_json::Value) {
    let response = router.clone().oneshot(request).await.expect("route");
    let status = response.status();
    let body = if status == StatusCode::NO_CONTENT {
        serde_json::Value::Null
    } else {
        json_body(response).await
    };
    (status, body)
}

/// A draft is saved without publishing, listed, previewed as pending, published through the
/// node's own compile, deleted once published, and audited at each step.
#[tokio::test]
async fn a_saved_draft_is_pending_until_it_is_published() {
    let trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = drafts_app(&trees, &audit);
    let cookie = admin_cookie(&router).await;

    let (status, saved) = send(
        &router,
        put_with_cookie(
            "/admin/config/channels",
            &with(
                pair(),
                serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"], "publish": false }),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{saved}");
    assert_eq!(saved["node"], "channels");
    assert_eq!(
        saved["body"],
        serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"] })
    );
    assert!(
        saved["base_version_id"].is_null(),
        "nothing was published before"
    );
    assert!(
        store_layer(&trees).await.get("channels").is_none(),
        "a draft publishes nothing"
    );

    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(listed["drafts"][0]["node"], "channels");
    assert_eq!(listed["drafts"][0]["stale"], false);

    let preview = |cookie: &str| {
        post_with_cookie(
            "/admin/config/preview",
            &with(
                pair(),
                serde_json::json!({ "node": "channels", "draft": true }),
            ),
            cookie,
        )
    };
    let (status, previewed) = send(&router, preview(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{previewed}");
    assert_eq!(previewed["unchanged"], false, "the draft is pending");

    let (status, published) = send(
        &router,
        post_with_cookie(
            "/admin/config/drafts/publish",
            &with(pair(), serde_json::json!({ "node": "channels" })),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    let version = published["config_version_id"]
        .as_str()
        .expect("a version")
        .to_owned();
    assert_eq!(
        store_layer(&trees).await["channels"]["enabled"],
        serde_json::json!(["SALES_CHANNEL_DINE_IN"])
    );
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(
        listed["drafts"],
        serde_json::json!([]),
        "a published draft is gone"
    );
    let (_, previewed) = send(&router, preview(&cookie)).await;
    assert_eq!(previewed["unchanged"], true, "no draft, nothing pending");

    let entries = audit.entries.lock().expect("lock").clone();
    let actions: Vec<&str> = entries.iter().map(|entry| entry.action.as_str()).collect();
    assert_eq!(actions, ["config.channels.save", "config.channels.publish"]);
    let save = entries[0].after.as_ref().expect("an after");
    assert_eq!(save["published"], false);
    let publish = entries[1].after.as_ref().expect("an after");
    assert_eq!(publish["config_version_id"], version.as_str());
    assert_eq!(publish["saved_by"], entries[0].actor.admin_id.as_str());
    assert!(publish["save_time"].is_string());
}

/// Another publish of the node makes a draft stale; publishing it is refused until the person
/// accepts that, and a save is refused by the same checks a publish runs.
#[tokio::test]
async fn a_draft_goes_stale_when_the_node_is_published_another_way() {
    let trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = drafts_app(&trees, &audit);
    let cookie = admin_cookie(&router).await;
    let tender = |accepted: &str, publish: bool| {
        put_with_cookie(
            "/admin/config/tender",
            &with(
                pair(),
                serde_json::json!({ "accepted": [accepted], "publish": publish }),
            ),
            &cookie,
        )
    };

    let (status, refused) = send(&router, tender("NOT_A_TENDER", false)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(
        listed["drafts"],
        serde_json::json!([]),
        "a refused save keeps nothing"
    );

    let (status, _) = send(&router, tender("PAYMENT_METHOD_CASH", false)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, published) = send(&router, tender("PAYMENT_METHOD_CARD", true)).await;
    assert_eq!(status, StatusCode::OK, "an old client publishes as before");
    let direct = audit
        .entries
        .lock()
        .expect("lock")
        .last()
        .cloned()
        .expect("an entry");
    assert_eq!(direct.action, "config.tender.publish");
    assert_eq!(
        direct.after.as_ref().expect("an after")["config_version_id"],
        published["config_version_id"],
        "a publish names the version it made"
    );

    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(listed["drafts"][0]["stale"], true);
    let publish_draft = |accept: bool| {
        post_with_cookie(
            "/admin/config/drafts/publish",
            &with(
                pair(),
                serde_json::json!({ "node": "tender", "accept_stale": accept }),
            ),
            &cookie,
        )
    };
    let (status, stale) = send(&router, publish_draft(false)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(stale["error"]["details"][0]["reason"], "CONFIG_DRAFT_STALE");
    let (status, _) = send(&router, publish_draft(true)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        store_layer(&trees).await["tender"]["accepted"],
        serde_json::json!(["PAYMENT_METHOD_CASH"])
    );
}

/// A draft is discarded once, audited, and only for a node a draft is kept for.
#[tokio::test]
async fn a_draft_is_discarded_and_only_drafts_of_the_seven_nodes_exist() {
    let trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = drafts_app(&trees, &audit);
    let cookie = admin_cookie(&router).await;

    let (status, saved) = send(
        &router,
        put_with_cookie(
            "/admin/config/qr",
            &with(
                pair(),
                serde_json::json!({
                    "staff_confirmation_required": true,
                    "per_table_limit": 5,
                    "rate_window_secs": 60,
                    "publish": false,
                }),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{saved}");
    let discard =
        |node: &str| delete_with_cookie(&format!("{}&node={node}", drafts_uri()), &cookie);
    assert_eq!(send(&router, discard("qr")).await.0, StatusCode::NO_CONTENT);
    assert_eq!(send(&router, discard("qr")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        send(&router, discard("menu")).await.0,
        StatusCode::BAD_REQUEST
    );
    let (status, _) = send(
        &router,
        post_with_cookie(
            "/admin/config/preview",
            &with(pair(), serde_json::json!({ "node": "menu", "draft": true })),
            &cookie,
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "no draft is kept for the menu"
    );
    assert!(store_layer(&trees).await.get("qr").is_none());
    let actions: Vec<String> = audit
        .entries
        .lock()
        .expect("lock")
        .iter()
        .map(|entry| entry.action.clone())
        .collect();
    assert_eq!(actions, ["config.qr.save", "config.qr.discard"]);
}
