// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A config tree's versions in their own table, its head on the row
//! ([ADR-0306](../../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md),
//! migration 0125).

use super::{block_on, prepared};
use pos_proto::{StoreId, TenantId, Ulid};
use serde_json::{Value, json};
use store_postgres::{PostgresConfigTrees, RowUpdate, StoredVersion};

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(0x0306_0001))
}

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x0306_0002))
}

/// A `ConfigTreeState` document with `k` and these versions, each `(id, nodes)`, whose effective
/// document is `{"n": <id>}`.
fn tree(k: u32, versions: &[(&str, &[&str])]) -> String {
    let history: Vec<Value> = versions
        .iter()
        .map(|(id, nodes)| json!({ "id": id, "effective": { "n": id }, "nodes": nodes }))
        .collect();
    json!({ "k": k, "layers": [{}, {}, {}, {}], "history": history }).to_string()
}

/// The ids in a loaded document's `history`, oldest first.
fn history_ids(loaded: &str) -> Vec<String> {
    let loaded: Value = serde_json::from_str(loaded).expect("a document");
    loaded
        .get("history")
        .and_then(Value::as_array)
        .expect("a history")
        .iter()
        .map(|version| version["id"].as_str().expect("an id").to_owned())
        .collect()
}

fn applied(update: RowUpdate) -> String {
    let applied = match update {
        RowUpdate::Updated(version) => Some(version),
        RowUpdate::VersionMismatch | RowUpdate::NotFound => None,
    };
    applied.expect("the save applies")
}

/// Publishes `versions` one save at a time, each on the row version the previous save returned, as
/// a run of publishes does: each save carries the versions loaded plus the new one.
async fn publish_each(trees: &PostgresConfigTrees, k: u32, versions: &[(&str, &[&str])]) {
    let mut row = None;
    for count in 1..=versions.len() {
        let document = tree(k, versions.get(..count).expect("in range"));
        row = Some(applied(
            trees
                .save_state(tenant(), store(), &document, row.as_deref())
                .await
                .expect("the save"),
        ));
    }
}

#[test]
fn a_publish_writes_one_version_row_and_a_load_carries_only_the_head() {
    block_on(async {
        let (database, admin) = prepared().await.expect("prepare the database");
        let trees = database.config_trees();
        publish_each(
            &trees,
            20,
            &[("V1", &["menu", "tax"]), ("V2", &["tax"]), ("V3", &[])],
        )
        .await;

        let (loaded, _) = trees
            .load_state(tenant(), store())
            .await
            .expect("load")
            .expect("a row");
        assert_eq!(
            history_ids(&loaded),
            ["V3"],
            "a write's load reads one document"
        );
        let row = admin
            .query_one(
                "SELECT state ? 'history', head_seq, head_version_id FROM config_trees",
                &[],
            )
            .await
            .expect("the row");
        assert!(!row.get::<_, bool>(0), "the row holds no history");
        assert_eq!(row.get::<_, i64>(1), 3);
        assert_eq!(row.get::<_, String>(2), "V3");
        assert_eq!(
            trees.head_version(tenant(), store()).await.expect("head"),
            Some(Some("V3".to_owned()))
        );
        assert_eq!(
            trees
                .stored_version_ids(tenant(), store())
                .await
                .expect("ids"),
            Some(vec!["V1".to_owned(), "V2".to_owned(), "V3".to_owned()])
        );
        let dated: Value = serde_json::from_str(
            &trees
                .stored_node_versions(tenant(), store())
                .await
                .expect("dates")
                .expect("a row"),
        )
        .expect("an object");
        assert_eq!(
            dated,
            json!({ "menu": "V1", "tax": "V2" }),
            "silence moves nothing"
        );
        assert_eq!(
            trees
                .stored_version(tenant(), store(), "V2")
                .await
                .expect("read"),
            Some(Some(StoredVersion {
                version_id: "V2".to_owned(),
                effective_json: r#"{"n": "V2"}"#.to_owned(),
                nodes_json: r#"["tax"]"#.to_owned(),
            }))
        );
        assert_eq!(
            trees
                .stored_version(tenant(), store(), "V9")
                .await
                .expect("read"),
            Some(None)
        );
        let other = StoreId::new(Ulid::from_u128(0x0306_0099));
        assert_eq!(
            trees
                .stored_version(tenant(), other, "V2")
                .await
                .expect("read"),
            None
        );
        assert_eq!(
            trees
                .stored_version_ids(tenant(), other)
                .await
                .expect("ids"),
            None
        );
        assert_eq!(
            trees.head_version(tenant(), other).await.expect("head"),
            None
        );
    });
}

#[test]
fn a_poll_load_carries_the_held_version_only_within_k() {
    block_on(async {
        let (database, _admin) = prepared().await.expect("prepare the database");
        let trees = database.config_trees();
        publish_each(
            &trees,
            2,
            &[("V1", &[]), ("V2", &[]), ("V3", &[]), ("V4", &[])],
        )
        .await;

        let sync = |held: &'static str| {
            let trees = trees.clone();
            async move {
                let (loaded, _) = trees
                    .load_state_for_sync(tenant(), store(), Some(held))
                    .await
                    .expect("load")
                    .expect("a row");
                history_ids(&loaded)
            }
        };
        assert_eq!(sync("V2").await, ["V2", "V4"], "two behind, within K = 2");
        assert_eq!(sync("V1").await, ["V4"], "three behind: a snapshot");
        assert_eq!(sync("V4").await, ["V4"], "the head itself");
        assert_eq!(sync("NEVER").await, ["V4"], "a version never published");
    });
}

#[test]
fn a_save_deletes_what_retention_no_longer_keeps_and_a_lost_race_writes_nothing() {
    block_on(async {
        let (database, admin) = prepared().await.expect("prepare the database");
        let trees = database.config_trees();
        let four: &[(&str, &[&str])] = &[("V1", &[]), ("V2", &[]), ("V3", &[]), ("V4", &[])];
        publish_each(&trees, 20, four).await;
        let (_, at) = trees
            .load_state(tenant(), store())
            .await
            .expect("load")
            .expect("a row");
        let with_fifth = tree(20, &[("V4", &[]), ("V5", &[])]);
        let after = applied(
            trees
                .save_state_keeping(tenant(), store(), &with_fifth, Some(&at), Some(2))
                .await
                .expect("the save"),
        );
        assert_eq!(
            trees
                .stored_version_ids(tenant(), store())
                .await
                .expect("ids"),
            Some(vec!["V4".to_owned(), "V5".to_owned()]),
            "the newest two are kept"
        );

        // A save on the row version before `after` lost its race: nothing is written.
        let stale = tree(20, &[("V5", &[]), ("V6", &[])]);
        assert_eq!(
            trees
                .save_state_keeping(tenant(), store(), &stale, Some(&at), Some(2))
                .await
                .expect("the save"),
            RowUpdate::VersionMismatch
        );
        let count: i64 = admin
            .query_one("SELECT count(*) FROM config_tree_versions", &[])
            .await
            .expect("count")
            .get(0);
        assert_eq!(count, 2, "the losing save inserted no version");
        assert_eq!(
            trees.head_version(tenant(), store()).await.expect("head"),
            Some(Some("V5".to_owned()))
        );
        let (_, now) = trees
            .load_state(tenant(), store())
            .await
            .expect("load")
            .expect("a row");
        assert_eq!(now, after);
    });
}

#[test]
fn the_migration_moves_a_trees_history_into_the_table() {
    block_on(async {
        let (database, admin) = prepared().await.expect("prepare the database");
        // A row as a cloud before ADR-0306 wrote it: the whole history in `state`.
        let legacy = tree(
            20,
            &[("V1", &["menu", "tax"]), ("V2", &["tax"]), ("V3", &[])],
        );
        admin
            .execute(
                "INSERT INTO config_trees (tenant_id, store_id, state) VALUES ($1, $2, $3::text::jsonb)",
                &[&tenant().to_string(), &store().to_string(), &legacy],
            )
            .await
            .expect("a legacy row");

        database.migrate().await.expect("migrate again");
        database
            .migrate()
            .await
            .expect("and again, changing nothing");

        let trees = database.config_trees();
        assert_eq!(
            trees
                .stored_version_ids(tenant(), store())
                .await
                .expect("ids"),
            Some(vec!["V1".to_owned(), "V2".to_owned(), "V3".to_owned()])
        );
        assert_eq!(
            trees.head_version(tenant(), store()).await.expect("head"),
            Some(Some("V3".to_owned()))
        );
        let row = admin
            .query_one(
                "SELECT state ? 'history', head_seq, node_versions::text FROM config_trees",
                &[],
            )
            .await
            .expect("the row");
        assert!(!row.get::<_, bool>(0), "the history left the row");
        assert_eq!(row.get::<_, i64>(1), 3);
        let dated: Value = serde_json::from_str(row.get(2)).expect("an object");
        assert_eq!(dated, json!({ "menu": "V1", "tax": "V2" }));
        let (loaded, at) = trees
            .load_state(tenant(), store())
            .await
            .expect("load")
            .expect("a row");
        assert_eq!(history_ids(&loaded), ["V3"]);

        // The next publish numbers its version after the copied ones.
        let next = tree(20, &[("V3", &[]), ("V4", &["menu"])]);
        applied(
            trees
                .save_state(tenant(), store(), &next, Some(&at))
                .await
                .expect("the save"),
        );
        let seq: i64 = admin
            .query_one(
                "SELECT seq FROM config_tree_versions WHERE version_id = 'V4'",
                &[],
            )
            .await
            .expect("the version")
            .get(0);
        assert_eq!(seq, 4);
    });
}
