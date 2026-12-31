// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store poll answers a store that already holds the current version from the head alone
//! ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
//! decision 4).

use std::sync::Mutex;

use axum::http::StatusCode;
use pos_cloud::auth::apikey::Scope;
use pos_cloud::config_tree::TreeHead;
use pos_cloud::{Cloud, http};
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
use tower::ServiceExt;

use crate::{
    ConfigRows, FakeConfigTrees, FakeKeys, FakeRollups, FakeWebhooks, admin_cookie, app_all, get,
    issue_store_key, json_body, provisioned_admin, put_with_etag, store_id, tenant,
};

/// The fake's head, read from its row without a load, as the table's own column answers it.
pub(crate) fn head(rows: &Mutex<ConfigRows>, tenant: TenantId, store: StoreId) -> Option<TreeHead> {
    rows.lock()
        .expect("lock")
        .get(&(tenant, store))
        .map(|tree| TreeHead {
            version: tree.record.history.last().map(|version| version.id),
        })
}

/// One value changed and nothing else: the store one version behind is sent the whole document, not a
/// patch it would drop and ask again after (ADR-0387).
#[tokio::test]
async fn a_store_one_version_behind_is_sent_the_whole_document_at_once() {
    let keys = FakeKeys::default();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        keys.clone(),
        provisioned_admin(),
        FakeConfigTrees::default(),
        FakeWebhooks::default(),
    ));
    let cookie = admin_cookie(&router).await;
    let (tenant_ulid, store_ulid) = (tenant().as_ulid(), store_id().as_ulid());
    let whole = |currency| serde_json::json!({ "locale": { "currency_code": currency }, "tips_enabled": false });
    let mut versions = Vec::new();
    let mut etag = "*".to_owned();
    for currency in ["JPY", "VND"] {
        let published = router
            .clone()
            .oneshot(put_with_etag(
                &format!("/admin/stores/{store_ulid}/config/store?tenant_id={tenant_ulid}"),
                &whole(currency),
                &cookie,
                &etag,
            ))
            .await
            .expect("route the publish");
        assert_eq!(published.status(), StatusCode::OK);
        etag = published
            .headers()
            .get(axum::http::header::ETAG)
            .and_then(|tag| tag.to_str().ok())
            .expect("the write's version")
            .to_owned();
        let body = json_body(published).await;
        versions.push(
            body["config_version_id"]
                .as_str()
                .expect("an id")
                .to_owned(),
        );
    }
    let token = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);

    let behind = router
        .oneshot(get(
            &format!(
                "/sync/stores/{store_ulid}/config?held_version={}",
                versions[0]
            ),
            Some(&token),
        ))
        .await
        .expect("route the sync");
    let update = &json_body(behind).await["update"];
    assert_eq!(update["update_kind"], "snapshot");
    assert_eq!(update["config_version_id"], versions[1].as_str());
    assert_eq!(update["document"], whole("VND"));
}

/// A load is detected by the fake's interposed publish, which lands on the next load and nothing
/// else: an up-to-date poll leaves it waiting, and a poll from a store that is behind takes it.
#[tokio::test]
async fn an_up_to_date_poll_loads_no_tree_and_a_behind_one_does() {
    let keys = FakeKeys::default();
    let trees = FakeConfigTrees::default();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        keys.clone(),
        provisioned_admin(),
        trees.clone(),
        FakeWebhooks::default(),
    ));
    let cookie = admin_cookie(&router).await;
    let (tenant_ulid, store_ulid) = (tenant().as_ulid(), store_id().as_ulid());
    let published = router
        .clone()
        .oneshot(put_with_etag(
            &format!("/admin/stores/{store_ulid}/config/store?tenant_id={tenant_ulid}"),
            &serde_json::json!({ "locale": { "currency_code": "VND" } }),
            &cookie,
            "*",
        ))
        .await
        .expect("route the publish");
    assert_eq!(published.status(), StatusCode::OK);
    let version = json_body(published).await["config_version_id"]
        .as_str()
        .expect("a version id")
        .to_owned();
    let token = issue_store_key(&keys, tenant(), store_id(), &[Scope::ReadConfig]);
    *trees.interpose.lock().expect("lock") =
        Some(("tips_enabled".to_owned(), serde_json::json!(true)));

    let current = router
        .clone()
        .oneshot(get(
            &format!("/sync/stores/{store_ulid}/config?held_version={version}"),
            Some(&token),
        ))
        .await
        .expect("route the sync");
    assert_eq!(current.status(), StatusCode::OK);
    assert_eq!(json_body(current).await["status"], "up_to_date");
    assert!(
        trees.interpose.lock().expect("lock").is_some(),
        "the head alone answered: no tree was loaded"
    );

    let behind = router
        .oneshot(get(
            &format!("/sync/stores/{store_ulid}/config"),
            Some(&token),
        ))
        .await
        .expect("route the sync");
    assert_eq!(json_body(behind).await["status"], "update");
    assert!(
        trees.interpose.lock().expect("lock").is_none(),
        "a store that is behind is sent the tree, which is loaded"
    );
}
