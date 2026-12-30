// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A check of a chain's pending changes compares a store as the preview of each node does (ADR-0382
//! decision 1), and keeps a digest of what it would write.

use std::sync::Arc;

use pos_cloud::change_checks::{ChainReader as _, Found, FoundChange};
use pos_cloud::fees::InMemoryFeeRules;
use pos_cloud::http;
use pos_cloud_config::config_drafts::{ConfigDrafts, InMemoryConfigDrafts};
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use tower::ServiceExt as _;

use crate::config_drafts::drafts_app_over;
use crate::fake_floor::FakeFloor;
use crate::{
    FakeAudit, FakeCampaigns, FakeCatalog, FakeConfigTrees, FakeInventory, FakePeople,
    FakeReasonCodes, FakeRegistry, FakeStoreGroups, FakeTaxRates, admin_cookie, author_a_menu,
    json_body, post_with_cookie, provisioned_admin, put_with_cookie, seed_menu_prerequisites,
    seed_store, settings_compile_over, store_group_app, store_id, tenant,
};

/// The reader over the same fakes the preview's application holds.
fn reader(
    trees: &FakeConfigTrees,
    catalog: &FakeCatalog,
    registry: &FakeRegistry,
    drafts: Arc<dyn ConfigDrafts>,
) -> http::ChangeReader<FakeConfigTrees> {
    http::ChangeReader::new(
        trees.clone(),
        http::batch_nodes(
            (
                catalog.clone(),
                pos_cloud_config::package_pin::InMemoryReleases::new(),
            ),
            FakeTaxRates::default(),
            FakeCampaigns,
            FakeInventory::default(),
            FakeReasonCodes::default(),
            (FakePeople::default(), trees.clone()),
            FakeFloor::default(),
            InMemoryFeeRules::new(),
            registry.clone(),
        ),
        settings_compile_over(registry.clone(), trees.clone(), provisioned_admin()),
        http::DraftNodes::new(drafts)
            .with_store_nodes(Arc::new(pos_cloud::countries::registry()), None),
    )
}

async fn compared(
    reader: &http::ChangeReader<FakeConfigTrees>,
    nodes: &[&str],
    store: StoreId,
) -> Vec<FoundChange> {
    let nodes: Vec<String> = nodes.iter().map(|node| (*node).to_owned()).collect();
    let chain = reader
        .read(tenant(), &nodes)
        .await
        .expect("the chain reads");
    chain.compare(store).await.expect("the store reads")
}

/// What a preview's answer says: nothing changes, so many fields change, or a refusal in its words.
fn previewed(preview: &serde_json::Value) -> Option<Result<usize, String>> {
    if let Some(words) = preview["error"]["message"].as_str() {
        return Some(Err(words.to_owned()));
    }
    if preview["unchanged"] == true {
        return None;
    }
    Some(Ok(preview["diff"].as_object().expect("a patch").len()))
}

/// The same of what a check found.
fn found_for(found: &[FoundChange], node: &str) -> Option<Result<usize, String>> {
    let mut of_node = found.iter().filter(|change| change.node == node);
    of_node.next().map(|change| match &change.found {
        Found::Change { digest, fields } => {
            assert_eq!(digest.len(), 64, "{digest}");
            Ok(*fields)
        }
        Found::Refused(words) => Err(words.clone()),
    })
}

#[tokio::test]
async fn it_finds_at_a_store_what_each_node_s_own_preview_finds() {
    let (trees, catalog, registry) = <(FakeConfigTrees, FakeCatalog, FakeRegistry)>::default();
    let store = store_id();
    seed_store(&registry, tenant(), store, true);
    let router = store_group_app(
        provisioned_admin(),
        FakeStoreGroups::default(),
        registry.clone(),
        trees.clone(),
        catalog.clone(),
    );
    let cookie = admin_cookie(&router).await;
    let menu_id = author_a_menu(&router, &cookie, &tenant().as_ulid().to_string()).await;
    // A store that runs the menu as it was before anything was placed on it.
    trees.seed_store_layer(
        tenant(),
        store,
        serde_json::json!({
            "tax": { "rates": [] },
            "locale": { "currency_code": "VND" },
            "menu": { "menu_id": menu_id, "channels": [] },
        }),
    );

    let nodes = [
        "tax",
        "menu",
        "settings",
        "reason_codes",
        "inventory",
        "floor",
        "permissions",
    ];
    let reader = reader(
        &trees,
        &catalog,
        &registry,
        Arc::new(InMemoryConfigDrafts::new()),
    );
    let found = compared(&reader, &nodes, store).await;
    let mut differing = 0;
    for node in nodes {
        let body = serde_json::json!({
            "tenant_id": tenant().as_ulid().to_string(),
            "store_id": store.as_ulid().to_string(),
            "node": node,
            "arguments": { "menu_id": menu_id },
        });
        let answer = router
            .clone()
            .oneshot(post_with_cookie("/admin/config/preview", &body, &cookie))
            .await
            .expect("route");
        let preview = previewed(&json_body(answer).await);
        assert_eq!(found_for(&found, node), preview, "{node}");
        differing += usize::from(matches!(preview, Some(Ok(_))));
    }
    assert!(
        differing > 1,
        "the store differs somewhere, or this holds nothing: {found:?}"
    );
    assert!(
        matches!(found_for(&found, "menu"), Some(Ok(_))),
        "the menu is one of them"
    );
    let again = compared(&reader, &nodes, store).await;
    assert_eq!(again, found, "the same value has the same digest");
}

#[tokio::test]
async fn a_node_that_was_not_asked_for_and_a_store_without_a_menu_are_left_out() {
    let (trees, catalog, registry) = <(FakeConfigTrees, FakeCatalog, FakeRegistry)>::default();
    let store = StoreId::new(Ulid::from_u128(77));
    seed_store(&registry, tenant(), store, true);
    seed_menu_prerequisites(&trees, tenant(), store);
    let reader = reader(
        &trees,
        &catalog,
        &registry,
        Arc::new(InMemoryConfigDrafts::new()),
    );
    assert!(compared(&reader, &["menu"], store).await.is_empty());
    let found = compared(&reader, &["settings"], store).await;
    assert!(found.iter().all(|change| change.node == "settings"));
}

#[tokio::test]
async fn a_saved_draft_is_found_and_one_that_no_longer_compiles_is_refused_in_its_own_words() {
    let trees = FakeConfigTrees::default();
    let drafts: Arc<dyn ConfigDrafts> = Arc::new(InMemoryConfigDrafts::new());
    let router = drafts_app_over(Arc::clone(&drafts), &trees, &FakeAudit::default());
    let cookie = admin_cookie(&router).await;
    let pair = |node: serde_json::Value| {
        let mut body = serde_json::json!({
            "tenant_id": tenant().as_ulid().to_string(),
            "store_id": store_id().as_ulid().to_string(),
        });
        body.as_object_mut()
            .expect("an object")
            .extend(node.as_object().expect("an object").clone());
        body
    };
    let saved = router
        .clone()
        .oneshot(put_with_cookie(
            "/admin/config/channels",
            &pair(serde_json::json!({ "enabled": ["SALES_CHANNEL_DINE_IN"], "publish": false })),
            &cookie,
        ))
        .await
        .expect("route");
    assert_eq!(saved.status(), axum::http::StatusCode::ACCEPTED);
    let reader = reader(
        &trees,
        &FakeCatalog::default(),
        &FakeRegistry::default(),
        Arc::clone(&drafts),
    );
    let preview = router
        .oneshot(post_with_cookie(
            "/admin/config/preview",
            &pair(serde_json::json!({ "node": "channels", "draft": true })),
            &cookie,
        ))
        .await
        .expect("route");
    let found = compared(&reader, &["channels"], store_id()).await;
    assert_eq!(
        found_for(&found, "channels"),
        previewed(&json_body(preview).await)
    );
    assert!(matches!(found_for(&found, "channels"), Some(Ok(_))));

    let mut draft = drafts
        .list(tenant(), store_id())
        .await
        .expect("read")
        .remove(0);
    draft.body = serde_json::json!({ "enabled": ["NOT_A_CHANNEL"] });
    drafts.put(tenant(), store_id(), &draft).await.expect("put");
    let found = compared(&reader, &["channels"], store_id()).await;
    assert!(
        matches!(&found[..], [FoundChange { found: Found::Refused(words), .. }] if !words.is_empty()),
        "{found:?}"
    );
}
