// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `ConfigTreeStore` over PostgreSQL keeps its history in a table of its own
//! ([ADR-0306](../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)):
//! publishes through the engine, a poll's snapshot-or-delta, the console's history reads, and
//! retention by the `config_history.versions_kept` setting.
//!
//! Gated behind the `integration` feature, off by default:
//!
//! ```text
//! DATABASE_URL="host=localhost port=5432 user=pos password=pos dbname=poscloud" \
//!     cargo test -p pos-cloud-config --features integration --test config_history_postgres
//! ```

#![cfg(feature = "integration")]

use pos_cloud_api::version::UpdateOutcome;
use pos_cloud_config::config_tree::{
    ConfigLevel, ConfigTree, ConfigTreeState, ConfigTreeStore, StructuralValidator, SyncOutcome,
    TreeHead, VersionLookup, merge::apply_merge_patch,
};
use pos_cloud_config::publish::{publish_automatically, publish_config_nodes};
use pos_fakes::FakeClock;
use pos_ports::config_store::ConfigUpdate;
use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use store_postgres::PostgresStore;

/// A tenant, a store and a version-id base no other run shares, so the test needs no truncation.
fn ids() -> (TenantId, StoreId, u128) {
    let random = pos_cloud_api::console::mint_ulid(1)
        .expect("OS entropy")
        .to_u128();
    let base = (random & u128::from(u64::MAX)) << 64;
    (
        TenantId::new(Ulid::from_u128(base | 1)),
        StoreId::new(Ulid::from_u128(base | 2)),
        base,
    )
}

/// Publishes `count` versions, each through a load and a conditional save as a route does; each
/// sets `n` and keeps `config_history.versions_kept` at `kept`, on a tree whose *K* is `k`.
/// Returns the version ids in order.
async fn publish<T: ConfigTreeStore + Sync>(
    trees: &T,
    (tenant, store, base): (TenantId, StoreId, u128),
    count: u128,
    (kept, k): (i64, usize),
) -> Vec<ConfigVersionId> {
    let mut published = Vec::new();
    for n in 1..=count {
        let loaded = trees.load(tenant, store).await.expect("load");
        let (mut tree, at) = match loaded {
            Some(tree) => (
                ConfigTree::from_state(store, StructuralValidator, tree.record),
                Some(tree.etag),
            ),
            None => (ConfigTree::new(store, StructuralValidator).with_k(k), None),
        };
        let id = ConfigVersionId::new(Ulid::from_u128(base | (0x1000 + n)));
        let document = serde_json::json!({ "n": n, "config_history": { "versions_kept": kept } });
        tree.publish(ConfigLevel::Store, document, id, vec!["n".to_owned()])
            .expect("publishes");
        let saved = trees
            .save(tenant, store, &tree.state(), at.as_ref())
            .await
            .expect("save");
        assert!(matches!(saved, UpdateOutcome::Updated(_)), "{saved:?}");
        published.push(id);
    }
    published
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_history_is_kept_apart_polled_cheaply_and_trimmed_by_the_setting() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let database = PostgresStore::connect(&url).expect("connect");
    database.migrate().await.expect("migrate");
    let trees = database.config_trees();
    let (tenant, store, base) = ids();

    // 30 publishes keeping 25: the 25 newest stay.
    let published = publish(&trees, (tenant, store, base), 30, (25, 20)).await;
    let head = *published.last().expect("published");
    assert_eq!(
        trees.head(tenant, store).await.expect("head"),
        Some(TreeHead {
            version: Some(head)
        })
    );
    let kept = trees
        .version_ids(tenant, store)
        .await
        .expect("ids")
        .expect("a tree");
    assert_eq!(kept, published.get(5..).expect("in range"));
    let loaded = trees
        .load(tenant, store)
        .await
        .expect("load")
        .expect("a tree");
    assert_eq!(
        loaded.record.history.len(),
        1,
        "a write's load reads one document"
    );

    // A poll from 3 behind is sent a delta; one older than K is sent a snapshot.
    let poll = |held: ConfigVersionId| {
        let trees = trees.clone();
        async move {
            let tree = trees
                .load_for_sync(tenant, store, Some(held))
                .await
                .expect("load")
                .expect("a tree")
                .record;
            ConfigTree::from_state(store, StructuralValidator, tree).update_for(Some(held))
        }
    };
    let three_behind = *published.get(26).expect("in range");
    assert!(matches!(
        poll(three_behind).await,
        SyncOutcome::Deliver(ConfigUpdate::Delta(_))
    ));
    let too_far = *published.get(6).expect("in range");
    assert!(matches!(
        poll(too_far).await,
        SyncOutcome::Deliver(ConfigUpdate::Snapshot(_))
    ));

    // The console reads one kept version, and not a trimmed one.
    match trees
        .version(tenant, store, three_behind)
        .await
        .expect("read")
    {
        VersionLookup::Found(version) => assert_eq!(version.effective["n"], 27),
        other => panic!("the version is kept: {other:?}"),
    }
    assert_eq!(
        trees
            .version(tenant, store, *published.first().expect("published"))
            .await
            .expect("read"),
        VersionLookup::Missing
    );
    let dated = trees
        .node_versions(tenant, store)
        .await
        .expect("dates")
        .expect("a tree");
    assert_eq!(dated.get("n"), Some(&head));

    // A tree whose K is above the setting keeps K + 1 all the same, so a delta stays possible.
    let (tenant, store, base) = ids();
    let published = publish(&trees, (tenant, store, base), 45, (25, 40)).await;
    let kept = trees
        .version_ids(tenant, store)
        .await
        .expect("ids")
        .expect("a tree");
    assert_eq!(
        kept,
        published.get(4..).expect("in range"),
        "41 kept, not 25"
    );
}

/// Two people as the people publish writes them. Nobody real.
fn staff() -> serde_json::Value {
    serde_json::json!([
        { "id": "01J0000000000000000000EMP1", "code": "C01", "name": "Fake One", "permissions": [], "pin_phc": "$argon2id$fake1" },
        { "id": "01J0000000000000000000EMP2", "code": "C02", "name": "Fake Two", "permissions": [], "pin_phc": null },
    ])
}

/// ADR-0362 decision 2: whoever publishes, a person or the cloud by itself, the version before keeps each
/// member of staff as their id, and a store on it is still sent the whole list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[expect(
    clippy::result_large_err,
    reason = "the composing closure's Err is an axum Response, the shape publish_automatically takes"
)]
async fn a_superseded_version_keeps_ids_alone_and_a_store_behind_gets_the_whole_staff_list() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let database = PostgresStore::connect(&url).expect("connect");
    database.migrate().await.expect("migrate");
    let trees = database.config_trees();
    let (tenant, store, _) = ids();
    let clock = FakeClock::new(
        Timestamp::from_milliseconds_since_epoch(1_800_000_000_000).expect("a time"),
    );

    let node = |key: &str, value: serde_json::Value| vec![(key.to_owned(), value)];
    let people = node("permissions", serde_json::json!({ "staff": staff() }));
    let tabs = node("tabs", serde_json::json!({}));
    let mut published = Vec::new();
    for nodes in [people, tabs] {
        let id = publish_config_nodes(&trees, &clock, tenant, store, ConfigLevel::Store, nodes)
            .await
            .expect("publishes");
        published.push(id);
    }
    let automatic = publish_automatically(&trees, &clock, tenant, store, |_| {
        Ok(node(
            "revoked_devices",
            serde_json::json!({ "device_ids": [] }),
        ))
    })
    .await
    .expect("publishes");
    let last = publish_automatically(&trees, &clock, tenant, store, |_| {
        Ok(node("erasures", serde_json::json!({ "subject_ids": [] })))
    })
    .await
    .expect("publishes");
    published.push(automatic);

    let ids_alone = serde_json::json!([
        { "id": "01J0000000000000000000EMP1" }, { "id": "01J0000000000000000000EMP2" },
    ]);
    // What a store that pulled the first version holds: the document as it was sent, not as it is kept.
    let as_sent = serde_json::json!({ "permissions": { "staff": staff() } });
    for held in published {
        let state: ConfigTreeState = trees
            .load_for_sync(tenant, store, Some(held))
            .await
            .expect("load")
            .expect("a tree")
            .record;
        let kept = state.history.first().expect("the held version");
        assert_eq!(kept.id, held);
        assert_eq!(kept.effective["permissions"]["staff"], ids_alone, "{held}");
        let tree = ConfigTree::from_state(store, StructuralValidator, state);
        let current = tree.current_effective().expect("published").clone();
        assert_eq!(current["permissions"]["staff"], staff(), "the current one");
        let SyncOutcome::Deliver(ConfigUpdate::Delta(delta)) = tree.update_for(Some(held)) else {
            panic!("a store within K is sent a delta");
        };
        assert_eq!(delta.to_config_version_id, last);
        let patch: serde_json::Value =
            serde_json::from_str(delta.patch.as_json()).expect("a patch is JSON");
        assert_eq!(patch["permissions"]["staff"], staff(), "whole, never ids");
        let mut applied = as_sent.clone();
        apply_merge_patch(&mut applied, &patch);
        assert_eq!(applied["permissions"], current["permissions"]);
    }
}
