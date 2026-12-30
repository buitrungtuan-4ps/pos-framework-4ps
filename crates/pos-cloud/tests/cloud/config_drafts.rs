// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store's form-driven nodes save a draft with `publish: false`, which is previewed, listed,
//! discarded or published, and goes stale when the node is published by another way (ADR-0331).

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use pos_cloud::audit::AuditSink;
use pos_cloud::config_tree::ConfigTreeStore;
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::{Cloud, http};
use pos_cloud_config::config_drafts::{
    ConfigDraft, ConfigDrafts, DraftsFuture, InMemoryConfigDrafts,
};
use pos_fakes::FakeStore;
use pos_proto::ids::{StoreId, TenantId};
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
    drafts_app_over(Arc::new(InMemoryConfigDrafts::new()), trees, audit)
}

/// [`drafts_app`] over the given draft store.
pub(crate) fn drafts_app_over(
    store: Arc<dyn ConfigDrafts>,
    trees: &FakeConfigTrees,
    audit: &FakeAudit,
) -> axum::Router {
    let admin = provisioned_admin();
    let drafts = http::DraftNodes::new(store.clone())
        .with_store_nodes(Arc::new(pos_cloud::countries::registry()), None);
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
    .merge(http::config_locale_router(
        &pos_cloud::countries::registry(),
        (trees.clone(), None),
        drafts.clone(),
        admin.clone(),
        clock(),
        recorder.clone(),
    ))
    .merge(http::config_store_profile_router(
        trees.clone(),
        drafts.clone(),
        admin.clone(),
        clock(),
        recorder.clone(),
        Arc::new(pos_cloud::countries::registry()),
    ))
    .merge(http::config_capabilities_router(
        trees.clone(),
        store,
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

/// Drafts of which somebody else saves another version right after the first read.
#[derive(Default)]
struct SavedMeanwhile {
    drafts: InMemoryConfigDrafts,
    next: Mutex<Option<ConfigDraft>>,
}

impl ConfigDrafts for SavedMeanwhile {
    fn list(&self, tenant: TenantId, store: StoreId) -> DraftsFuture<'_, Vec<ConfigDraft>> {
        Box::pin(async move {
            let read = self.drafts.list(tenant, store).await?;
            let next = self.next.lock().expect("lock").take();
            if let Some(next) = next {
                self.drafts.put(tenant, store, &next).await?;
            }
            Ok(read)
        })
    }

    fn put<'a>(&'a self, t: TenantId, s: StoreId, d: &'a ConfigDraft) -> DraftsFuture<'a, ()> {
        self.drafts.put(t, s, d)
    }

    fn delete<'a>(&'a self, t: TenantId, s: StoreId, node: &'a str) -> DraftsFuture<'a, bool> {
        self.drafts.delete(t, s, node)
    }

    fn delete_saved<'a>(
        &'a self,
        t: TenantId,
        s: StoreId,
        d: &'a ConfigDraft,
    ) -> DraftsFuture<'a, bool> {
        self.drafts.delete_saved(t, s, d)
    }

    fn delete_store(&self, t: TenantId, s: StoreId) -> DraftsFuture<'_, u64> {
        self.drafts.delete_store(t, s)
    }
}

/// A draft saved while the one before it is being published stays, and reads as stale: it was written before
/// that publish.
#[tokio::test]
async fn a_draft_saved_while_another_is_published_is_kept() {
    let trees = FakeConfigTrees::default();
    let drafts = Arc::new(SavedMeanwhile::default());
    let router = drafts_app_over(drafts.clone(), &trees, &FakeAudit::default());
    let cookie = admin_cookie(&router).await;
    let enabled = |channel: &str| serde_json::json!({ "enabled": [channel] });
    let mut save = with(pair(), enabled("SALES_CHANNEL_DINE_IN"));
    save["publish"] = serde_json::json!(false);
    let save = put_with_cookie("/admin/config/channels", &save, &cookie);
    assert_eq!(send(&router, save).await.0, StatusCode::ACCEPTED);
    let mut newer = drafts.list(tenant(), store_id()).await.expect("list");
    let mut newer = newer.remove(0);
    newer.body = enabled("SALES_CHANNEL_TAKEAWAY");
    *drafts.next.lock().expect("lock") = Some(newer);

    let publish = with(pair(), serde_json::json!({ "node": "channels" }));
    let publish = post_with_cookie("/admin/config/drafts/publish", &publish, &cookie);
    assert_eq!(send(&router, publish).await.0, StatusCode::OK);
    assert_eq!(
        store_layer(&trees).await["channels"],
        enabled("SALES_CHANNEL_DINE_IN"),
        "what was read is what was published"
    );
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(
        listed["drafts"][0]["body"],
        enabled("SALES_CHANNEL_TAKEAWAY")
    );
    assert_eq!(listed["drafts"][0]["stale"], true);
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

/// The store's locale, its legal identity and its capability flags save drafts the same way, and
/// each draft publishes through its route's own check.
#[tokio::test]
async fn locale_store_profile_and_capabilities_save_and_publish_drafts() {
    let trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = drafts_app(&trees, &audit);
    let cookie = admin_cookie(&router).await;
    let saves = [
        (
            "/admin/config/locale",
            "locale",
            serde_json::json!({
                "country_code": "VN",
                "currency_code": "VND",
                "timezone": "Asia/Ho_Chi_Minh",
                "cutoff_hour": 4,
            }),
        ),
        (
            "/admin/config/store-profile",
            "store_profile",
            serde_json::json!({ "legal_name": "  Demo Pizza Co.  " }),
        ),
        (
            "/admin/config/capabilities",
            "capabilities",
            serde_json::json!({ "flags": { "tips_enabled": true } }),
        ),
    ];
    for (uri, node, body) in saves {
        let body = with(with(pair(), body), serde_json::json!({ "publish": false }));
        let (status, draft) = send(&router, put_with_cookie(uri, &body, &cookie)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{node}: {draft}");
        assert_eq!(draft["node"], node);
        let (status, previewed) = send(
            &router,
            post_with_cookie(
                "/admin/config/preview",
                &with(pair(), serde_json::json!({ "node": node, "draft": true })),
                &cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{node}: {previewed}");
        assert_eq!(previewed["unchanged"], false, "{node} is pending");
    }
    assert!(
        store_layer(&trees).await.is_null(),
        "three saves published nothing"
    );

    for node in ["locale", "store_profile", "capabilities"] {
        let (status, published) = send(
            &router,
            post_with_cookie(
                "/admin/config/drafts/publish",
                &with(pair(), serde_json::json!({ "node": node })),
                &cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{node}: {published}");
    }
    let layer = store_layer(&trees).await;
    assert_eq!(layer["locale"]["currency_code"], "VND");
    assert_eq!(
        layer["store_profile"]["legal_name"], "Demo Pizza Co.",
        "published through the profile's own trim"
    );
    assert_eq!(layer["tips_enabled"], true);
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(listed["drafts"], serde_json::json!([]));
    let actions: Vec<String> = audit
        .entries
        .lock()
        .expect("lock")
        .iter()
        .map(|entry| entry.action.clone())
        .collect();
    assert_eq!(
        actions,
        [
            "config.locale.save",
            "config.store_profile.save",
            "config.capabilities.save",
            "config.locale.publish",
            "config.store_profile.publish",
            "config.capabilities.publish",
        ]
    );
}

/// An archived store publishes nothing more, so archiving it deletes its drafts (ADR-0331
/// decision 7); another store's stay. Its people are settled in the same act (ADR-0362, amendment 1).
#[tokio::test]
async fn archiving_a_store_deletes_its_drafts() {
    use pos_cloud::starting_roles::RoleSeeder;
    use pos_cloud_config::config_drafts::{ConfigDraft, ConfigDrafts};

    let drafts = Arc::new(InMemoryConfigDrafts::new());
    let settled = crate::registry_apps::SettledStores::default();
    let registry = FakeRegistry::default();
    let trees = FakeConfigTrees::default();
    let admin = provisioned_admin();
    let router = http::router(app_all(
        Cloud::new(FakeStore::new()),
        FakeRollups::default(),
        FakeKeys::default(),
        admin.clone(),
        trees.clone(),
        FakeWebhooks::default(),
    ))
    .merge(http::registry_router(
        registry.clone(),
        admin,
        clock(),
        Arc::new(pos_cloud::audit::NoopAuditRecorder),
        Arc::new(RoleSeeder::new(FakePeople::default())),
        crate::registry_apps::starting_settings_over(&registry, &trees),
        (drafts.clone(), Arc::new(settled.clone())),
    ));
    let cookie = admin_cookie(&router).await;
    let (tenant_status, tenant_body) = send(
        &router,
        post_with_cookie(
            "/admin/tenants",
            &serde_json::json!({ "name": "Demo" }),
            &cookie,
        ),
    )
    .await;
    assert_eq!(tenant_status, StatusCode::CREATED, "{tenant_body}");
    let tenant_id = tenant_body["tenant_id"]
        .as_str()
        .expect("a tenant id")
        .to_owned();
    let mut stores = Vec::new();
    for name in ["Bến Thành", "Thảo Điền"] {
        let (status, store) = send(
            &router,
            post_with_cookie(
                "/admin/stores",
                &serde_json::json!({ "tenant_id": tenant_id, "name": name }),
                &cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{store}");
        stores.push(store);
    }
    let tenant_ulid = TenantId::new(tenant_id.parse().expect("a ulid"));
    let store_ulid = |store: &serde_json::Value| {
        StoreId::new(
            store["store_id"]
                .as_str()
                .expect("a store id")
                .parse()
                .expect("a ulid"),
        )
    };
    let draft = ConfigDraft {
        node: "channels".to_owned(),
        body: serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"] }),
        node_keys: vec!["channels".to_owned()],
        base_version_id: None,
        saved_by: "admin".to_owned(),
        save_time: pos_proto::time::Timestamp::from_milliseconds_since_epoch(1_800_000_000_000)
            .expect("a time"),
    };
    for store in &stores {
        drafts
            .put(tenant_ulid, store_ulid(store), &draft)
            .await
            .expect("saved");
    }

    let archived = router
        .clone()
        .oneshot(crate::patch_with_etag(
            &format!("/admin/stores/{}", stores[0]["store_id"].as_str().expect("id")),
            &serde_json::json!({ "tenant_id": tenant_id, "name": "Bến Thành", "status": "archived" }),
            &cookie,
            stores[0]["etag"].as_str().expect("an etag"),
        ))
        .await
        .expect("route archive");
    assert_eq!(archived.status(), StatusCode::OK);
    let settled = settled.0.lock().expect("lock").clone();
    assert_eq!(
        settled,
        [store_ulid(&stores[0])],
        "and its people are published again"
    );
    let left = |store| drafts.list(tenant_ulid, store_ulid(store));
    assert!(left(&stores[0]).await.expect("listed").is_empty());
    assert_eq!(left(&stores[1]).await.expect("listed").len(), 1);
}

/// `origins` is the eighth draft node (ADR-0343): a save runs the origin rule the publish runs,
/// keeps nothing when refused, is pending in the preview, and publishes through the node's compile.
#[tokio::test]
async fn origins_save_a_draft_that_is_checked_previewed_and_published() {
    let trees = FakeConfigTrees::default();
    let audit = FakeAudit::default();
    let router = drafts_app(&trees, &audit);
    let cookie = admin_cookie(&router).await;
    let origins = |allowed: &str, publish: bool| {
        put_with_cookie(
            "/admin/config/origins",
            &with(
                pair(),
                serde_json::json!({ "allowed": [allowed], "publish": publish }),
            ),
            &cookie,
        )
    };

    let (status, refused) = send(&router, origins("*", false)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(
        listed["drafts"],
        serde_json::json!([]),
        "a refused save keeps nothing"
    );

    let (status, saved) = send(&router, origins("https://app.example.test", false)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{saved}");
    assert_eq!(saved["node"], "origins");
    assert_eq!(
        saved["body"],
        serde_json::json!({ "allowed": ["https://app.example.test"] })
    );
    assert!(
        store_layer(&trees).await.get("origins").is_none(),
        "a draft publishes nothing"
    );

    let (status, previewed) = send(
        &router,
        post_with_cookie(
            "/admin/config/preview",
            &with(
                pair(),
                serde_json::json!({ "node": "origins", "draft": true }),
            ),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{previewed}");
    assert_eq!(previewed["unchanged"], false, "the draft is pending");

    let (status, published) = send(
        &router,
        post_with_cookie(
            "/admin/config/drafts/publish",
            &with(pair(), serde_json::json!({ "node": "origins" })),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(
        store_layer(&trees).await["origins"]["allowed"],
        serde_json::json!(["https://app.example.test"])
    );
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(
        listed["drafts"],
        serde_json::json!([]),
        "a published draft is gone"
    );

    // An older client that sends no `publish` publishes as before, and makes a later draft stale.
    let (status, _) = send(&router, origins("https://second.example.test", false)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = send(
        &router,
        put_with_cookie(
            "/admin/config/origins",
            &with(pair(), serde_json::json!({ "allowed": [] })),
            &cookie,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "no publish field publishes");
    let (_, listed) = send(&router, get_with_cookie(&drafts_uri(), &cookie)).await;
    assert_eq!(listed["drafts"][0]["stale"], true);

    let actions: Vec<String> = audit
        .entries
        .lock()
        .expect("lock")
        .iter()
        .map(|entry| entry.action.clone())
        .collect();
    assert_eq!(
        actions,
        [
            "config.origins.save",
            "config.origins.publish",
            "config.origins.save",
            "config.origins.publish"
        ]
    );
}
