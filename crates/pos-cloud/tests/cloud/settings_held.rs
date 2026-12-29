// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Settings are authored, then published
//! ([ADR-0323](../../../../docs/adr/0323-settings-are-authored-then-published.md)): a write or a
//! clear with `publish: false` saves the value after every check and publishes nothing, the
//! generic preview's `settings` node shows the store as pending, and a settings publish makes it
//! live.

use std::sync::Arc;

use axum::http::StatusCode;
use pos_cloud::audit::{AuditSink, AuditStore};
use pos_proto::ids::StoreId;
use tower::ServiceExt;

use crate::{
    FakeAudit, NO_SHIFT_SELLING, admin_cookie, delete_with_cookie, json_body, outcomes,
    post_with_cookie, put_with_cookie, settings_app, settings_app_with, settings_brand,
    settings_stores, tenant, tenant_layer_node,
};

const REFUSE: &str = "NO_SHIFT_SELLING_REFUSE";

/// A brand-scope write of `shift.no_shift_selling`, saved only.
fn saved_only(value: &str) -> serde_json::Value {
    serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "setting_key": NO_SHIFT_SELLING,
        "scope": "SETTING_SCOPE_BRAND",
        "scope_id": settings_brand().to_string(),
        "value": value,
        "publish": false,
    })
}

/// `POST /admin/config/preview` of the `settings` node at `store_id`.
async fn preview(router: &axum::Router, cookie: &str, store_id: StoreId) -> serde_json::Value {
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": store_id.to_string(),
        "node": "settings",
    });
    let answered = router
        .clone()
        .oneshot(post_with_cookie("/admin/config/preview", &body, cookie))
        .await
        .expect("route the preview");
    assert_eq!(answered.status(), StatusCode::OK);
    json_body(answered).await
}

/// Publishes the settings of `store_id`, or of every store, and returns the outcomes.
async fn publish(
    router: &axum::Router,
    cookie: &str,
    store_id: Option<StoreId>,
) -> Vec<(String, String)> {
    let mut body = serde_json::json!({ "tenant_id": tenant().as_ulid().to_string() });
    if let Some(store_id) = store_id {
        body["store_id"] = serde_json::json!(store_id.to_string());
    }
    let answered = router
        .clone()
        .oneshot(post_with_cookie("/admin/settings/publish", &body, cookie))
        .await
        .expect("route the publish");
    assert_eq!(answered.status(), StatusCode::OK);
    outcomes(&json_body(answered).await)
}

/// What `store_id`'s Tenant layer carries for `shift.no_shift_selling`.
async fn runs(config_trees: &crate::FakeConfigTrees, store_id: StoreId) -> Option<String> {
    tenant_layer_node(config_trees, store_id, "shift")
        .await
        .and_then(|shift| shift["no_shift_selling"].as_str().map(str::to_owned))
}

#[tokio::test]
async fn a_saved_value_is_held_shown_as_pending_and_made_live_by_a_settings_publish() {
    let audit = FakeAudit::default();
    let (router, config_trees, _) = settings_app_with(Arc::new(AuditSink::new(audit.clone())));
    let cookie = admin_cookie(&router).await;
    let [first, second, third] = settings_stores();
    publish(&router, &cookie, None).await;
    let before = runs(&config_trees, first).await;
    assert_ne!(before.as_deref(), Some(REFUSE));

    let saved = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &saved_only(REFUSE),
            &cookie,
        ))
        .await
        .expect("route the write");
    assert_eq!(saved.status(), StatusCode::OK);
    assert_eq!(
        outcomes(&json_body(saved).await),
        vec![
            (first.to_string(), "SETTING_PUBLISH_HELD".to_owned()),
            (second.to_string(), "SETTING_PUBLISH_HELD".to_owned()),
        ],
        "each store the brand reaches, held"
    );
    assert_eq!(
        runs(&config_trees, first).await,
        before,
        "nothing published"
    );

    // Pending is derived: the brand's stores would change, the third would not.
    let pending = preview(&router, &cookie, first).await;
    assert_eq!(pending["node"], "settings");
    assert_eq!(pending["unchanged"], false);
    assert_eq!(pending["diff"]["shift"]["no_shift_selling"], REFUSE);
    assert_eq!(preview(&router, &cookie, third).await["unchanged"], true);

    // The audit says who saved it, and that it is not yet live.
    let entries = audit.list(None, 10).await.expect("list");
    let saved_entry = entries
        .iter()
        .find(|entry| entry.action == "setting.set")
        .expect("the write is audited");
    assert_eq!(
        saved_entry.after,
        Some(serde_json::json!({ "value": REFUSE, "published": false }))
    );

    assert_eq!(
        publish(&router, &cookie, Some(first)).await,
        vec![(first.to_string(), "SETTING_PUBLISH_APPLIED".to_owned())]
    );
    assert_eq!(runs(&config_trees, first).await.as_deref(), Some(REFUSE));
    assert_eq!(preview(&router, &cookie, first).await["unchanged"], true);
    assert_eq!(
        preview(&router, &cookie, second).await["unchanged"],
        false,
        "the store not yet published to is still pending"
    );
}

#[tokio::test]
async fn a_clear_with_publish_false_is_held_and_shows_as_pending() {
    let (router, config_trees, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let [first, ..] = settings_stores();
    let mut published = saved_only(REFUSE);
    published["publish"] = serde_json::json!(true);
    let written = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &published, &cookie))
        .await
        .expect("route the write");
    assert_eq!(written.status(), StatusCode::OK);
    assert_eq!(runs(&config_trees, first).await.as_deref(), Some(REFUSE));

    let cleared = router
        .clone()
        .oneshot(delete_with_cookie(
            &format!(
                "/admin/settings?tenant_id={}&setting_key={NO_SHIFT_SELLING}\
                 &scope=SETTING_SCOPE_BRAND&scope_id={}&publish=false",
                tenant().as_ulid(),
                settings_brand()
            ),
            &cookie,
        ))
        .await
        .expect("route the clear");
    assert_eq!(cleared.status(), StatusCode::OK);
    assert!(
        outcomes(&json_body(cleared).await)
            .iter()
            .all(|(_, outcome)| outcome == "SETTING_PUBLISH_HELD")
    );
    assert_eq!(
        runs(&config_trees, first).await.as_deref(),
        Some(REFUSE),
        "the store still runs the cleared value"
    );
    assert_eq!(preview(&router, &cookie, first).await["unchanged"], false);
}

#[tokio::test]
async fn a_held_write_still_runs_every_check_and_confirms_its_notice_when_saved() {
    let audit = FakeAudit::default();
    let (router, config_trees, _) = settings_app_with(Arc::new(AuditSink::new(audit.clone())));
    let cookie = admin_cookie(&router).await;
    let [first, ..] = settings_stores();
    let drawer = |confirmed: bool| {
        serde_json::json!({
            "tenant_id": tenant().as_ulid().to_string(),
            "setting_key": "shift.drawer_access",
            "scope": "SETTING_SCOPE_STORE",
            "scope_id": first.to_string(),
            "value": "DRAWER_ACCESS_ASSIGNED",
            "notice_confirmed": confirmed,
            "publish": false,
        })
    };
    let refused = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &drawer(false), &cookie))
        .await
        .expect("route the write");
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let not_a_value = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/settings",
            &saved_only("NOT_A_CHOICE"),
            &cookie,
        ))
        .await
        .expect("route the write");
    assert_eq!(not_a_value.status(), StatusCode::BAD_REQUEST);
    assert!(audit.list(None, 10).await.expect("list").is_empty());

    let saved = router
        .clone()
        .oneshot(put_with_cookie("/admin/settings", &drawer(true), &cookie))
        .await
        .expect("route the write");
    assert_eq!(saved.status(), StatusCode::OK);
    let entries = audit.list(None, 10).await.expect("list");
    let [entry] = entries.as_slice() else {
        panic!("one entry for the write: {entries:?}");
    };
    assert_eq!(
        entry.after,
        Some(serde_json::json!({
            "value": "DRAWER_ACCESS_ASSIGNED",
            "notice_confirmed": true,
            "notice": "settings.item.shift.drawer_access.confirm",
            "published": false,
        }))
    );
    assert!(
        tenant_layer_node(&config_trees, first, "shift")
            .await
            .is_none(),
        "nothing was published"
    );
}

#[tokio::test]
async fn the_settings_preview_refuses_a_store_the_tenant_does_not_have() {
    let (router, _, _) = settings_app();
    let cookie = admin_cookie(&router).await;
    let body = serde_json::json!({
        "tenant_id": tenant().as_ulid().to_string(),
        "store_id": pos_proto::ulid::Ulid::from_u128(0xDEAD).to_string(),
        "node": "settings",
    });
    let answered = router
        .oneshot(post_with_cookie("/admin/config/preview", &body, &cookie))
        .await
        .expect("route the preview");
    assert_eq!(answered.status(), StatusCode::NOT_FOUND);
}

/// Lowering how long stores keep their events is counted, refused until its notice is confirmed, and
/// recorded with how many stores it reaches; raising it is a plain write, and a clear that lowers it is a
/// lowering (ADR-0374 decision 3).
#[tokio::test]
async fn lowering_event_retention_is_counted_confirmed_and_recorded() {
    const KEY: &str = "retention.event_log_days";
    let audit = FakeAudit::default();
    let (router, _, _) = settings_app_with(Arc::new(AuditSink::new(audit.clone())));
    let cookie = admin_cookie(&router).await;
    let [first, ..] = settings_stores();
    let every = ("SETTING_SCOPE_TENANT", tenant().to_string());
    let own = ("SETTING_SCOPE_STORE", first.to_string());
    let answer = async |request: axum::http::Request<axum::body::Body>| {
        let response = router.clone().oneshot(request).await.expect("route");
        (response.status(), json_body(response).await)
    };
    let put = |(scope, scope_id): &(&str, String), days: i64, confirmed: bool, publish: bool| {
        let body = serde_json::json!({
            "tenant_id": tenant().to_string(), "setting_key": KEY, "scope": scope,
            "scope_id": scope_id, "value": days, "notice_confirmed": confirmed, "publish": publish,
        });
        put_with_cookie("/admin/settings", &body, &cookie)
    };
    let place = |(scope, scope_id): &(&str, String)| {
        format!(
            "tenant_id={}&setting_key={KEY}&scope={scope}&scope_id={scope_id}",
            tenant()
        )
    };
    let lowering = |at: &(&str, String), value: &str| {
        crate::get_with_cookie(
            &format!("/admin/settings/lowering?{}{value}", place(at)),
            &cookie,
        )
    };

    // Raised for all three, then for one of them more, with no notice.
    assert_eq!(
        answer(put(&every, 120, false, true)).await.0,
        StatusCode::OK
    );
    assert_eq!(answer(put(&own, 365, false, true)).await.0, StatusCode::OK);
    assert_eq!(answer(lowering(&every, "&value=119")).await.1["stores"], 2);
    assert_eq!(answer(lowering(&every, "&value=120")).await.1["stores"], 0);
    assert_eq!(answer(lowering(&own, "")).await.1["stores"], 1, "a clear");
    let elsewhere = answer(lowering(&every, "&value=29")).await.0;
    assert_eq!(elsewhere, StatusCode::BAD_REQUEST, "out of range");

    let (status, body) = answer(put(&every, 60, false, true)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["details"][0]["field"], "notice_confirmed");
    assert_eq!(
        body["error"]["details"][0]["reason"],
        "CONFIRMATION_REQUIRED"
    );
    let clear = |confirmed: bool| {
        let uri = format!(
            "/admin/settings?{}&notice_confirmed={confirmed}",
            place(&own)
        );
        delete_with_cookie(&uri, &cookie)
    };
    assert_eq!(answer(clear(false)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(audit.list(None, 10).await.expect("list").len(), 2);

    // Saved and not applied: it has deleted nothing, so the next write is still a lowering.
    assert_eq!(answer(put(&every, 60, true, false)).await.0, StatusCode::OK);
    assert_eq!(answer(lowering(&every, "&value=61")).await.1["stores"], 2);
    assert_eq!(answer(clear(true)).await.0, StatusCode::OK);
    let entries = audit.list(None, 10).await.expect("list");
    let notice = "settings.item.retention.event_log_days.confirm";
    let after: Vec<_> = entries.iter().take(2).map(|entry| &entry.after).collect();
    assert_eq!(
        after,
        [
            &Some(serde_json::json!({
                "notice_confirmed": true, "notice": notice, "stores_lowered": 1,
            })),
            &Some(serde_json::json!({
                "value": 60, "notice_confirmed": true, "notice": notice, "stores_lowered": 2,
                "published": false,
            })),
        ]
    );
}
